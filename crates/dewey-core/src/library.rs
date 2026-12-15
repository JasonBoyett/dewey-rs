//! Turns scanned entries into a planned library layout, then reconciles the symlinks on disk
//! with that plan. Only symlinks inside the library root are ever created or removed.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use crate::category::{Category, CategoryId};
use crate::fs::FileSystem;
use crate::layout::link_subpath;
use crate::naming::{clash_free_names, SourceFile};
use crate::time::year_month;
use crate::types::{FileEntry, FileId};

/// Gives every entry its link path and clash-free name. Entries in disabled or unknown
/// categories are dropped. Duplicate IDs keep their first occurrence.
pub fn plan(library_root: &Path, categories: &[Category], entries: &[FileEntry]) -> Vec<FileEntry> {
    let mut seen = HashSet::new();
    let unique: Vec<FileEntry> = entries
        .iter()
        .filter(|e| seen.insert(e.id.key()))
        .cloned()
        .collect();

    let mut groups: HashMap<CategoryId, Vec<usize>> = HashMap::new();
    for (i, e) in unique.iter().enumerate() {
        groups.entry(e.category).or_default().push(i);
    }

    let mut out: Vec<Option<FileEntry>> = unique.iter().cloned().map(Some).collect();
    for (cat_id, idxs) in groups {
        let cat = categories.iter().find(|c| c.id == cat_id);
        let cat = match cat {
            Some(c) if c.settings.enabled => c,
            _ => {
                for i in idxs {
                    out[i] = None;
                }
                continue;
            }
        };
        let sources: Vec<SourceFile> = idxs
            .iter()
            .map(|&i| SourceFile::new(&unique[i].original_path))
            .collect();
        let names = clash_free_names(&sources);
        for (pos, &i) in idxs.iter().enumerate() {
            let e = out[i].as_mut().expect("entry was just pushed");
            let (year, month) = year_month(e.id.created);
            let ext = e
                .original_path
                .extension()
                .map(|x| x.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let sub = link_subpath(cat.settings.layout, &names[pos], &ext, year, month, &sources[pos]);
            e.link_path = library_root.join(&cat.name).join(sub).join(&names[pos]);
            e.name = names[pos].clone();
        }
    }
    out.into_iter().flatten().collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Added(FileEntry),
    Removed(FileId),
    Moved { id: FileId, new_path: PathBuf },
}

#[derive(Debug, Default)]
pub struct Reconciled {
    pub changes: Vec<Change>,
    pub created: u64,
    pub removed: u64,
    pub errors: Vec<String>,
    /// Entries whose link could not be made. The caller should leave them out of the index.
    pub failed: Vec<FileId>,
}

/// Brings the library in line with `planned`.
///
/// Order matters: removals first, so a link can move to a name another link just vacated,
/// then creations, then a sweep that removes any symlink in the library the plan does not expect.
pub fn reconcile(
    fs: &dyn FileSystem,
    library_root: &Path,
    old: &[FileEntry],
    planned: &[FileEntry],
) -> Reconciled {
    let mut rep = Reconciled::default();
    let old_by: HashMap<String, &FileEntry> = old.iter().map(|e| (e.id.key(), e)).collect();
    let new_by: HashMap<String, &FileEntry> = planned.iter().map(|e| (e.id.key(), e)).collect();

    // Phase 1: remove links that are gone or have to move.
    for o in old {
        let stale = match new_by.get(&o.id.key()) {
            None => true,
            Some(n) => n.link_path != o.link_path,
        };
        if stale {
            if let Err(e) = remove_link(fs, library_root, &o.link_path) {
                rep.errors.push(e);
            }
            rep.changes.push(Change::Removed(o.id.clone()));
            rep.removed += 1;
        }
    }

    // Phase 2: make sure every planned link exists and points at its original.
    for n in planned {
        match ensure_link(fs, library_root, n) {
            Err(e) => {
                rep.errors.push(e);
                rep.failed.push(n.id.clone());
            }
            Ok(()) => match old_by.get(&n.id.key()) {
                None => {
                    rep.changes.push(Change::Added(n.clone()));
                    rep.created += 1;
                }
                Some(o) if o.link_path != n.link_path => {
                    rep.changes.push(Change::Added(n.clone()));
                    rep.created += 1;
                }
                Some(o) if o.original_path != n.original_path => {
                    rep.changes.push(Change::Moved {
                        id: n.id.clone(),
                        new_path: n.original_path.clone(),
                    });
                }
                Some(_) => {}
            },
        }
    }

    // Phase 3: sweep for symlinks in the library that the plan does not expect.
    let expected: HashSet<&PathBuf> = planned.iter().map(|e| &e.link_path).collect();
    for link in list_links(fs, library_root) {
        if !expected.contains(&link) {
            if let Err(e) = remove_link(fs, library_root, &link) {
                rep.errors.push(e);
            }
        }
    }
    rep
}

/// Removes every symlink in the library, then the empty folders left behind.
pub fn remove_all(fs: &dyn FileSystem, library_root: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    for link in list_links(fs, library_root) {
        if let Err(e) = remove_link(fs, library_root, &link) {
            errors.push(e);
        }
    }
    remove_empty_tree(fs, library_root);
    errors
}

fn remove_empty_tree(fs: &dyn FileSystem, dir: &Path) {
    if let Ok(entries) = fs.read_dir(dir) {
        for e in entries {
            if fs.metadata(&e.path).is_ok_and(|m| m.is_dir && !m.is_symlink) {
                remove_empty_tree(fs, &e.path);
            }
        }
    }
    // Fails harmlessly when the folder is not empty.
    let _ = fs.remove_dir(dir);
}

fn in_library(root: &Path, path: &Path) -> Result<(), String> {
    if path.starts_with(root) {
        Ok(())
    } else {
        Err(format!("{} is outside the library", path.display()))
    }
}

fn remove_link(fs: &dyn FileSystem, root: &Path, link: &Path) -> Result<(), String> {
    in_library(root, link)?;
    match fs.remove_link(link) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {}", link.display(), e)),
    }
}

fn ensure_link(fs: &dyn FileSystem, root: &Path, n: &FileEntry) -> Result<(), String> {
    let link = &n.link_path;
    in_library(root, link)?;
    match fs.metadata(link) {
        Ok(m) if m.is_symlink => match fs.read_link(link) {
            Ok(target) if target == n.original_path => return Ok(()),
            _ => remove_link(fs, root, link)?,
        },
        Ok(_) => {
            return Err(format!(
                "{}: refusing to overwrite a real file in the library",
                link.display()
            ))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {}", link.display(), e)),
    }
    if let Some(parent) = link.parent() {
        fs.create_dir_all(parent)
            .map_err(|e| format!("{}: {}", parent.display(), e))?;
    }
    fs.create_symlink(&n.original_path, link)
        .map_err(|e| format!("{}: {}", link.display(), e))
}

/// Every symlink under `dir`, without following any link.
pub fn list_links(fs: &dyn FileSystem, dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs.read_dir(dir) else {
        return out;
    };
    for e in entries {
        match fs.metadata(&e.path) {
            Ok(m) if m.is_symlink => out.push(e.path),
            Ok(m) if m.is_dir => out.extend(list_links(fs, &e.path)),
            _ => {}
        }
    }
    out
}
