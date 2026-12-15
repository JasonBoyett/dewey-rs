//! Operations the OS does on a UI's behalf: open a file, or reveal it in the file manager.
//! These only launch the OS's own tools. Dewey itself never changes the file.
//!
//! On macOS and Linux the launcher's exit status is checked, so a file the OS cannot open is
//! reported. On Windows `explorer` exits non-zero even on success, so only a failure to start
//! it is reported.

use std::io;
use std::path::Path;
use std::process::Command;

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
        Err(io::Error::other(format!("the system could not open it ({status})")))
    }
}
