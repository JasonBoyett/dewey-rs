//! Operations the OS does on a UI's behalf: open a file, or reveal it in the file manager.
//! These only launch the OS's own tools. Dewey itself never changes the file.

use std::io;
use std::path::Path;
use std::process::Command;

/// Opens a file with its default application.
pub fn open(path: &Path) -> io::Result<()> {
    spawn_open(path)
}

/// Shows a file in the platform file manager, selected where the platform allows it.
/// Linux file managers have no standard "select" flag, so the containing folder is opened.
pub fn reveal(path: &Path) -> io::Result<()> {
    if cfg!(target_os = "macos") {
        Command::new("open").arg("-R").arg(path).spawn().map(drop)
    } else if cfg!(windows) {
        Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn()
            .map(drop)
    } else {
        let dir = path.parent().unwrap_or(path);
        Command::new("xdg-open").arg(dir).spawn().map(drop)
    }
}

fn spawn_open(path: &Path) -> io::Result<()> {
    if cfg!(target_os = "macos") {
        Command::new("open").arg(path).spawn().map(drop)
    } else if cfg!(windows) {
        Command::new("explorer").arg(path).spawn().map(drop)
    } else {
        Command::new("xdg-open").arg(path).spawn().map(drop)
    }
}
