//! The scanner walks the scan roots and decides what each file or folder becomes.
//! It reads only; it never writes to disk.

use std::path::{Path, PathBuf};

use crate::category::{category_for_extension, Category, CategoryId};
use crate::code_detect::{classify_folder, confirm_hinted_folder, is_source_file, FolderInfo, FolderVerdict, ProjectMarker};
use crate::fs::{DirEntry, FileMeta, FileSystem};
use crate::settings::Settings;
use crate::types::{EntryKind, FileEntry};

/// macOS and other package folders whose contents belong to the app that owns them. They are
/// skipped entirely: linking their internals would flood the library with caches and sidecars.
pub const SKIPPED_PACKAGE_EXTENSIONS: &[&str] = &[
    "photoslibrary",
    "photolibrary",
    "app",
    "bundle",
    "framework",
    "band",
    "logicx",
    "fcpbundle",
    "imovielibrary",
    "musiclibrary",
    "lrdata",
    "xcarchive",
];

/// Everything the scanner needs, owned so a scan can run without borrowing the service.
#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub scan_roots: Vec<PathBuf>,
    pub exclusions: Vec<PathBuf>,
    pub skip_hidden: bool,
    pub library_root: PathBuf,
    pub categories: Vec<Category>,
}

impl ScanConfig {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            scan_roots: s.scan_roots.clone(),
            exclusions: s.exclusions.clone(),
            skip_hidden: s.skip_hidden,
            library_root: s.library_root.clone(),
            categories: s.categories.clone(),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct ScanOutput {
    pub entries: Vec<FileEntry>,
    /// Human-readable problems, one per failed path.
    pub errors: Vec<String>,
    /// Paths that could not be read. Index entries under these are kept, not unlinked.
    pub errored: Vec<PathBuf>,
    pub scanned: u64,
}

pub fn scan(fs: &dyn FileSystem, cfg: &ScanConfig) -> ScanOutput {
    let code = cfg
        .categories
        .iter()
        .find(|c| c.name == "Code" && c.settings.enabled)
        .map(|c| c.id);
    let mut w = Walker {
        fs,
        cfg,
        code,
        out: ScanOutput::default(),
    };
    for root in &cfg.scan_roots {
        w.walk(root, true);
    }
    w.out
}

/// Scans only the given paths: a file is classified on its own, a folder is walked as a
/// subtree. A path that no longer exists yields nothing, which is how deletions show up.
/// This is what keeps incremental updates cheap; nothing outside `paths` is read.
pub fn scan_paths(fs: &dyn FileSystem, cfg: &ScanConfig, paths: &[PathBuf]) -> ScanOutput {
    let code = cfg
        .categories
        .iter()
        .find(|c| c.name == "Code" && c.settings.enabled)
        .map(|c| c.id);
    let mut w = Walker {
        fs,
        cfg,
        code,
        out: ScanOutput::default(),
    };
    for path in paths {
        match fs.metadata(path) {
            Ok(m) if m.is_symlink => {}
            Ok(m) if m.is_dir && is_key(path) => {
                if let Some(name) = path.file_name() {
                    w.file(&DirEntry { name: name.to_string_lossy().into_owned(), path: path.clone() }, &m);
                }
            }
            Ok(m) if m.is_dir => {
                let is_root = cfg.scan_roots.iter().any(|r| r == path);
                w.walk(path, is_root);
            }
            Ok(m) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                w.file(&DirEntry { name, path: path.clone() }, &m);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => w.error(path, &e),
        }
    }
    w.out
}

struct Walker<'a> {
    fs: &'a dyn FileSystem,
    cfg: &'a ScanConfig,
    code: Option<CategoryId>,
    out: ScanOutput,
}

impl Walker<'_> {
    fn walk(&mut self, dir: &Path, is_root: bool) {
        if !is_root && self.skipped(dir) {
            return;
        }
        let entries = match self.fs.read_dir(dir) {
            Ok(e) => e,
            Err(e) => {
                self.error(dir, &e);
                return;
            }
        };

        // Symlinks are never followed, so they are dropped here. Everything else is kept.
        let mut listed: Vec<(DirEntry, FileMeta)> = Vec::new();
        for e in entries {
            match self.fs.metadata(&e.path) {
                Ok(m) if !m.is_symlink => listed.push((e, m)),
                Ok(_) => {}
                Err(err) => self.error(&e.path, &err),
            }
        }

        // Classify with every child name, hidden ones included: `.git` is the proof.
        let info = FolderInfo {
            entries: listed.iter().map(|(e, m)| (e.name.clone(), m.is_dir)).collect(),
        };
        if !is_root {
            if let FolderVerdict::Project(marker) = classify_folder(&info) {
                self.project(dir, marker);
                return;
            }
            let has_source = listed
                .iter()
                .any(|(e, m)| !m.is_dir && is_source_file(&e.name));
            if has_source {
                // Look one level deeper before believing a loose source file.
                let children: Vec<FolderInfo> = listed
                    .iter()
                    .filter(|(_, m)| m.is_dir)
                    .filter_map(|(e, _)| {
                        self.fs.read_dir(&e.path).ok().map(|kids| FolderInfo {
                            // Only markers are checked one level down, and those ignore is_dir.
                            entries: kids.into_iter().map(|k| (k.name, true)).collect(),
                        })
                    })
                    .collect();
                if let Some(marker) = confirm_hinted_folder(&info, &children) {
                    self.project(dir, marker);
                    return;
                }
            }
        }

        for (e, m) in listed {
            if m.is_dir {
                if self.cfg.skip_hidden && is_hidden(&e.name) {
                    continue;
                }
                if let Some(ext) = package_extension(&e.name) {
                    if ext == "key" {
                        self.file(&e, &m);
                        continue;
                    }
                    if SKIPPED_PACKAGE_EXTENSIONS.contains(&ext.as_str()) {
                        continue;
                    }
                    // A document package such as .pages is one document, linked as a unit.
                    if let Some(cat) = category_for_extension(&self.cfg.categories, &ext) {
                        self.out.scanned += 1;
                        self.out.entries.push(FileEntry {
                            id: m.id.clone(),
                            kind: EntryKind::File,
                            original_path: e.path.clone(),
                            link_path: PathBuf::new(),
                            name: e.name.clone(),
                            category: cat,
                            size: m.size,
                            modified: m.modified,
                            is_cloud_only: m.is_cloud_only,
                        });
                        continue;
                    }
                }
                self.walk(&e.path, false);
            } else if !(self.cfg.skip_hidden && is_hidden(&e.name)) {
                self.file(&e, &m);
            }
        }
    }

    fn skipped(&self, dir: &Path) -> bool {
        dir.starts_with(&self.cfg.library_root)
            || self.cfg.exclusions.iter().any(|x| dir.starts_with(x))
            || (self.cfg.skip_hidden
                && dir.file_name().is_some_and(|n| is_hidden(&n.to_string_lossy())))
    }

    fn project(&mut self, dir: &Path, marker: ProjectMarker) {
        let Some(code) = self.code else { return };
        match self.fs.metadata(dir) {
            Ok(m) => {
                self.out.scanned += 1;
                self.out.entries.push(FileEntry {
                    id: m.id,
                    kind: EntryKind::Project(marker),
                    original_path: dir.to_path_buf(),
                    link_path: PathBuf::new(),
                    name: dir
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    category: code,
                    size: 0,
                    modified: m.modified,
                    is_cloud_only: false,
                });
            }
            Err(e) => self.error(dir, &e),
        }
    }

    fn file(&mut self, e: &DirEntry, m: &FileMeta) {
        self.out.scanned += 1;
        // `.name.icloud` stubs stand in for files that are not local. Skipped for now; the
        // stub's target is not present on disk, so a link to it would be broken.
        if e.name.starts_with('.') && e.name.ends_with(".icloud") {
            return;
        }
        let category = if is_source_file(&e.name) {
            self.code
        } else {
            let ext = e
                .path
                .extension()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default();
            category_for_extension(&self.cfg.categories, &ext)
        };
        let Some(cat_id) = category else { return };
        if !valid_document(self.fs, &e.path, m) {
            return;
        }
        let min = self
            .cfg
            .categories
            .iter()
            .find(|c| c.id == cat_id)
            .and_then(|c| c.settings.min_size_bytes);
        if min.is_some_and(|min| m.size < min) {
            return;
        }
        self.out.entries.push(FileEntry {
            id: m.id.clone(),
            kind: EntryKind::File,
            original_path: e.path.clone(),
            link_path: PathBuf::new(),
            name: e.name.clone(),
            category: cat_id,
            size: m.size,
            modified: m.modified,
            is_cloud_only: m.is_cloud_only,
        });
    }

    fn error(&mut self, path: &Path, err: &std::io::Error) {
        self.out.errors.push(format!("{}: {}", path.display(), err));
        self.out.errored.push(path.to_path_buf());
    }
}

fn is_key(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("key"))
}

/// Require positive package evidence before exposing a possible private key to previews.
pub(crate) fn valid_document(fs: &dyn FileSystem, path: &Path, meta: &FileMeta) -> bool {
    if !is_key(path) { return true; }
    if meta.is_cloud_only || meta.is_symlink { return false; }
    if !meta.is_dir { return fs.keynote_archive(path); }
    crate::fs::KEYNOTE_MARKERS.iter().any(|marker| {
        fs.metadata(&path.join(marker)).is_ok_and(|m| !m.is_dir && !m.is_symlink)
    })
}

/// The lowercase extension of a folder name, such as `pages` for `Report.pages`.
fn package_extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}
