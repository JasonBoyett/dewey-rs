//! Operations the OS does on a UI's behalf: open a file, or reveal it in the file manager.
//! Previews and thumbnails are read-only. Dewey itself never changes the file.
//!
//! On macOS and Linux the launcher's exit status is checked, so a file the OS cannot open is
//! reported. On Windows `explorer` exits non-zero even on success, so only a failure to start
//! it is reported.

use crate::{EntryKind, FileEntry};
use std::io;
use std::io::Read;
use std::path::Path;
use std::process::Command;

pub enum Preview {
    Image(&'static str, Vec<u8>),
    Text(String),
    Message(&'static str),
}

/// Only inspect the selected local file. Never ask a thumbnail provider to hydrate a placeholder.
pub fn preview(entry: &FileEntry) -> Preview {
    if entry.is_cloud_only {
        return Preview::Message("Cloud only. Open to download.");
    }
    if !matches!(entry.kind, EntryKind::File) {
        return Preview::Message("Project folder");
    }
    local_preview(&entry.original_path).unwrap_or(Preview::Message("Preview unavailable"))
}

fn local_preview(path: &Path) -> Option<Preview> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "txt" | "md" | "csv" | "json" | "log" | "xml" | "html" | "css" | "js" | "ts" | "rs"
        | "py" | "toml" | "yaml" | "yml" => {
            let mut bytes = Vec::new();
            std::fs::File::open(path)
                .ok()?
                .take(8193)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.contains(&0) {
                return None;
            }
            let mut text = String::from_utf8_lossy(&bytes[..bytes.len().min(8192)]).into_owned();
            if bytes.len() > 8192 {
                text.push_str("\n…");
            }
            Some(Preview::Text(text))
        }
        _ => image_preview(path, &ext, 720),
    }
}

#[cfg(target_os = "macos")]
fn image_preview(path: &Path, _: &str, size: u32) -> Option<Preview> {
    let dir = tempfile::tempdir().ok()?;
    let result = Command::new("/usr/bin/qlmanage")
        .args(["-t", "-s", &size.to_string(), "-o"])
        .arg(dir.path())
        .arg(path)
        .output()
        .ok()?;
    if !result.status.success() {
        return None;
    }
    let mut name = path.file_name()?.to_owned();
    name.push(".png");
    Some(Preview::Image(
        "png",
        std::fs::read(dir.path().join(name)).ok()?,
    ))
}

#[cfg(not(target_os = "macos"))]
fn image_preview(path: &Path, ext: &str, _: u32) -> Option<Preview> {
    let kind = match ext {
        "jpg" | "jpeg" => "jpeg",
        "png" => "png",
        "webp" => "webp",
        "gif" => "gif",
        _ => return None,
    };
    const LIMIT: u64 = 12 * 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= LIMIT).then_some(Preview::Image(kind, bytes))
}

/// PNG for a row or grid tile. Quick Look can render documents as well as photos.
pub fn thumbnail(entry: &FileEntry, size: u32) -> Option<Vec<u8>> {
    let path = &entry.original_path;
    if entry.is_cloud_only
        || entry.kind != EntryKind::File
        || !path.symlink_metadata().ok()?.is_file()
    {
        return None;
    }
    let size = size.clamp(96, 512);
    #[cfg(target_os = "macos")]
    {
        match image_preview(path, "", size)? {
            Preview::Image("png", bytes) if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Some(bytes),
            _ => None,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut reader = image::ImageReader::open(path).ok()?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let thumb = reader.decode().ok()?.thumbnail(size, size);
        let mut png = io::Cursor::new(Vec::new());
        thumb.write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(png.into_inner())
    }
}

/// Opens a file with its default application.
pub fn open(path: &Path) -> io::Result<()> {
    if cfg!(target_os = "macos") {
        run_checked(Command::new("open").arg(path))
    } else if cfg!(windows) {
        Command::new("explorer").arg(path).spawn().map(drop)
    } else {
        run_checked(Command::new("xdg-open").arg(path))
    }
}

/// Shows a file in the platform file manager, selected where the platform allows it.
/// Linux file managers have no standard "select" flag, so the containing folder is opened.
pub fn reveal(path: &Path) -> io::Result<()> {
    if cfg!(target_os = "macos") {
        run_checked(Command::new("open").arg("-R").arg(path))
    } else if cfg!(windows) {
        Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn()
            .map(drop)
    } else {
        let dir = path.parent().unwrap_or(path);
        run_checked(Command::new("xdg-open").arg(dir))
    }
}

fn run_checked(cmd: &mut Command) -> io::Result<()> {
    let status = cmd.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "the system could not open it ({status})"
        )))
    }
}
