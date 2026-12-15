//! dewey-daemon: keeps the library in sync and serves the UIs over a local socket.
//!
//! Commands:
//!   scan                         run one full scan and print the report
//!   serve                        scan at startup, watch files, scan on the backstop interval,
//!                                and serve the socket
//!   uninstall [--keep-settings]  remove every library link, then the library and index
//!
//! Not yet built: login-item registration, Windows named pipes.

use std::error::Error;
use std::process::ExitCode;
use std::sync::Arc;

use dewey_core::{Dewey, Index, Locations, RealFs, Settings};
use dewey_daemon::daemon::Daemon;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn open_service(loc: &Locations) -> Result<Dewey<RealFs>> {
    let index = Index::open(&loc.index)?;
    let defaults = Settings::defaults(&loc.home, &loc.library);
    Ok(Dewey::open(RealFs, index, defaults)?)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let loc = match Locations::resolve() {
        Ok(l) => l,
        Err(e) => return fail(e.into()),
    };
    let result = match args.first().map(String::as_str) {
        Some("scan") => scan_once(&loc),
        Some("serve") => serve(&loc),
        Some("uninstall") => uninstall(&loc, args.iter().any(|a| a == "--keep-settings")),
        _ => {
            eprintln!("usage: dewey-daemon <scan | serve | uninstall [--keep-settings]>");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

fn fail(e: Box<dyn Error>) -> ExitCode {
    eprintln!("dewey-daemon: {e}");
    ExitCode::FAILURE
}

fn scan_once(loc: &Locations) -> Result<()> {
    let mut svc = open_service(loc)?;
    let (report, _) = svc.scan()?;
    println!(
        "scanned {} items, {} linked ({} new, {} removed)",
        report.scanned, report.linked, report.created, report.removed
    );
    for e in &report.errors {
        eprintln!("skipped: {e}");
    }
    Ok(())
}

fn uninstall(loc: &Locations, keep_settings: bool) -> Result<()> {
    let _ = std::fs::remove_file(&loc.socket);
    for e in dewey_core::library::remove_all(&RealFs, &loc.library) {
        eprintln!("could not remove: {e}");
    }
    if keep_settings {
        let mut index = Index::open(&loc.index)?;
        index.replace_all(&[])?;
        println!("removed all links; kept settings");
    } else {
        if loc.index.exists() {
            std::fs::remove_file(&loc.index)?;
        }
        println!("removed all links, the index and settings");
    }
    Ok(())
}

#[cfg(not(unix))]
fn serve(_loc: &Locations) -> Result<()> {
    Err("serve needs a Unix socket; named pipes on Windows are not built yet".into())
}

#[cfg(unix)]
fn serve(loc: &Locations) -> Result<()> {
    use std::os::unix::net::UnixListener;
    use std::thread;
    use std::time::Duration;

    use dewey_daemon::{server, watch};

    if let Some(dir) = loc.socket.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let daemon = Arc::new(Daemon::new(open_service(loc)?));

    match daemon.scan() {
        Ok(r) => eprintln!("startup scan: {} linked, {} errors", r.linked, r.errors.len()),
        Err(e) => eprintln!("startup scan failed: {e}"),
    }

    let interval = Duration::from_secs(daemon.settings().scan_interval_secs.max(60));
    {
        let daemon = daemon.clone();
        thread::spawn(move || loop {
            thread::sleep(interval);
            match daemon.scan() {
                Ok(r) => eprintln!("backstop scan: {} linked, {} errors", r.linked, r.errors.len()),
                Err(e) => eprintln!("backstop scan failed: {e}"),
            }
        });
    }

    let watch_tx = watch::spawn(daemon.clone());

    let _ = std::fs::remove_file(&loc.socket);
    let listener = UnixListener::bind(&loc.socket)?;
    eprintln!("listening on {}", loc.socket.display());
    server::serve(listener, daemon, Some(watch_tx))?;
    Ok(())
}
