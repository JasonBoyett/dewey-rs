//! The file system boundary. Everything the core reads or writes on disk goes through here,
//! so the core can be tested against `MockFs` with no disk access.

use std::io;
use std::path::{Path, PathBuf};

use crate::time::system_time_secs;
use crate::types::FileId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMeta {
    pub id: FileId,
    pub size: u64,
    pub modified: i64,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_cloud_only: bool,
}

pub trait FileSystem: Send + Sync {
    /// A .key suffix alone is ambiguous. Check archive metadata without extracting files.
    fn keynote_archive(&self, _path: &Path) -> bool {
        false
    }
    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>>;
    /// Like `lstat`: describes the path itself and never follows a symlink.
    fn metadata(&self, path: &Path) -> io::Result<FileMeta>;
    /// Like `stat`: true when the path resolves to something.
    fn exists(&self, path: &Path) -> bool;
    fn read_link(&self, path: &Path) -> io::Result<PathBuf>;
    fn create_symlink(&self, target: &Path, link: &Path) -> io::Result<()>;
    /// Removes a symlink only. Must refuse anything that is not a symlink.
    fn remove_link(&self, link: &Path) -> io::Result<()>;
    /// Removes an empty directory only.
    fn remove_dir(&self, path: &Path) -> io::Result<()>;
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;
}

/// The real file system.
pub struct RealFs;

impl FileSystem for RealFs {
    fn keynote_archive(&self, path: &Path) -> bool {
        use std::io::{Read, Seek};
        let Ok(meta) = path.symlink_metadata() else { return false };
        if !meta.is_file() || cloud_only(&meta) {
            return false;
        }
        let Ok(mut file) = std::fs::File::open(path) else { return false };
        let mut header = [0; 4];
        if file.read_exact(&mut header).is_err() || header != *b"PK\x03\x04" || file.rewind().is_err() {
            return false;
        }
        let Ok(archive) = zip::ZipArchive::new(file) else { return false };
        KEYNOTE_MARKERS.iter().any(|name| archive.index_for_name(name).is_some())
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            out.push(DirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.path(),
            });
        }
        Ok(out)
    }

    fn metadata(&self, path: &Path) -> io::Result<FileMeta> {
        let m = std::fs::symlink_metadata(path)?;
        Ok(meta_from(path, &m))
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::read_link(path)
    }

    fn create_symlink(&self, target: &Path, link: &Path) -> io::Result<()> {
        make_link(target, link)
    }

    fn remove_link(&self, link: &Path) -> io::Result<()> {
        unlink(link)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }
}

pub(crate) const KEYNOTE_MARKERS: &[&str] = &["Index/Document.iwa", "index.apxl", "index.apxl.gz"];

fn cloud_only(meta: &std::fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        meta.st_flags() & 0x40000000 != 0 // SF_DATALESS
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & (0x1000 | 0x40000 | 0x400000) != 0 // offline or recall on access
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    { let _ = meta; false }
}

fn meta_from(path: &Path, m: &std::fs::Metadata) -> FileMeta {
    let modified = m.modified().map(system_time_secs).unwrap_or(0);
    let created = m
        .created()
        .or_else(|_| m.modified())
        .map(system_time_secs)
        .unwrap_or(0);
    let (volume_id, file_id) = platform_ids(path, m);
    FileMeta {
        id: FileId { volume_id, file_id, created },
        size: m.len(),
        modified,
        is_dir: m.is_dir(),
        is_symlink: m.file_type().is_symlink(),
        is_cloud_only: cloud_only(m),
    }
}

#[cfg(unix)]
fn platform_ids(_path: &Path, m: &std::fs::Metadata) -> (u64, u128) {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino() as u128)
}

#[cfg(not(unix))]
fn platform_ids(path: &Path, _m: &std::fs::Metadata) -> (u64, u128) {
    // TODO: real volume serial and file ID on Windows. Until then identity falls back to the
    // path, which means a move is seen as delete plus create.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (0, hash as u128)
}

#[cfg(unix)]
fn make_link(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn make_link(target: &Path, link: &Path) -> io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

fn unlink(link: &Path) -> io::Result<()> {
    let md = std::fs::symlink_metadata(link)?;
    if !md.file_type().is_symlink() {
        return Err(io::Error::other(format!(
            "refusing to remove {}: not a symlink",
            link.display()
        )));
    }
    remove_symlink_entry(link, &md)
}

#[cfg(not(windows))]
fn remove_symlink_entry(link: &Path, _md: &std::fs::Metadata) -> io::Result<()> {
    std::fs::remove_file(link)
}

#[cfg(windows)]
fn remove_symlink_entry(link: &Path, md: &std::fs::Metadata) -> io::Result<()> {
    use std::os::windows::fs::FileTypeExt;
    if md.file_type().is_symlink_dir() {
        std::fs::remove_dir(link)
    } else {
        std::fs::remove_file(link)
    }
}
