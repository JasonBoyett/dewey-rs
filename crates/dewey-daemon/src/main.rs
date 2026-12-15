//! dewey-daemon: keeps the library in sync and serves the UIs over a local socket.
//!
//! Commands:
//!   scan                      run one full scan and print the report
//!   serve                     scan at startup, scan on the backstop interval, serve the socket
//!   uninstall [--keep-settings]  remove every library link, then the library and index
//!
//! Not yet built: login-item registration, file watching (`notify`), Windows named pipes.
//! Until watching exists, the backstop scan is the only thing that picks up changes.

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

use dewey_core::{Dewey, Index, RealFs, Settings};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Paths {
    home: PathBuf,
    library: PathBuf,
    index: PathBuf,
    socket: PathBuf,
}

impl Paths {
    fn resolve() -> Result<Self> {
        let base = directories::BaseDirs::new().ok_or("could not find the home directory")?;
        let state = base.data_dir().join("dewey-daemon");
        Ok(Self {
            home: base.home_dir().to_path_buf(),
            library: base.data_dir().join(".dewey"),
            index: state.join("index.sqlite"),
            socket: state.join("daemon.sock"),
        })
    }
}

fn open_service(p: &Paths) -> Result<Dewey<RealFs>> {
    let index = Index::open(&p.index)?;
    let defaults = Settings::defaults(&p.home, &p.library);
    Ok(Dewey::open(RealFs, index, defaults)?)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let paths = match Paths::resolve() {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let result = match args.first().map(String::as_str) {
        Some("scan") => scan_once(&paths),
        Some("serve") => serve(&paths),
        Some("uninstall") => uninstall(&paths, args.iter().any(|a| a == "--keep-settings")),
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

fn scan_once(p: &Paths) -> Result<()> {
    let mut svc = open_service(p)?;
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

fn uninstall(p: &Paths, keep_settings: bool) -> Result<()> {
    let _ = std::fs::remove_file(&p.socket);
    let errors = dewey_core::library::remove_all(&RealFs, &p.library);
    for e in &errors {
        eprintln!("could not remove: {e}");
    }
    if keep_settings {
        let mut index = Index::open(&p.index)?;
        index.replace_all(&[])?;
        println!("removed all links; kept settings");
    } else {
        if p.index.exists() {
            std::fs::remove_file(&p.index)?;
        }
        println!("removed all links, the index and settings");
    }
    Ok(())
}

#[cfg(not(unix))]
fn serve(_p: &Paths) -> Result<()> {
    Err("serve needs a Unix socket; named pipes on Windows are not built yet".into())
}

#[cfg(unix)]
fn serve(p: &Paths) -> Result<()> {
    use std::io::Write;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::thread;
    use std::time::Duration;

    use dewey_core::{Request, Response, ServerMessage};

    type Shared = Arc<Mutex<Dewey<RealFs>>>;

    fn lock(svc: &Shared) -> MutexGuard<'_, Dewey<RealFs>> {
        svc.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(w: &mut impl Write, msg: &ServerMessage) -> std::io::Result<()> {
        let line = serde_json::to_string(msg).map_err(std::io::Error::other)?;
        w.write_all(line.as_bytes())?;
        w.write_all(b"\n")
    }

    fn handle_client(stream: UnixStream, svc: Shared) {
        let Ok(read_half) = stream.try_clone() else { return };
        let mut write_half = stream;
        use std::io::BufRead;
        for line in std::io::BufReader::new(read_half).lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let (response, events) = match serde_json::from_str::<Request>(&line) {
                Ok(req) => lock(&svc).handle(req),
                Err(e) => (Response::Error(format!("bad request: {e}")), vec![]),
            };
            for ev in events {
                if send(&mut write_half, &ServerMessage::Event(ev)).is_err() {
                    return;
                }
            }
            if send(&mut write_half, &ServerMessage::Response(response)).is_err() {
                return;
            }
        }
    }

    if let Some(dir) = p.socket.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let svc: Shared = Arc::new(Mutex::new(open_service(p)?));

    // Startup scan, then the backstop on the configured interval.
    let interval = {
        let mut s = lock(&svc);
        match s.scan() {
            Ok((r, _)) => eprintln!("startup scan: {} linked, {} errors", r.linked, r.errors.len()),
            Err(e) => eprintln!("startup scan failed: {e}"),
        }
        Duration::from_secs(s.settings().scan_interval_secs.max(60))
    };
    {
        let svc = svc.clone();
        thread::spawn(move || loop {
            thread::sleep(interval);
            match lock(&svc).scan() {
                Ok((r, _)) => eprintln!("backstop scan: {} linked, {} errors", r.linked, r.errors.len()),
                Err(e) => eprintln!("backstop scan failed: {e}"),
            }
        });
    }

    let _ = std::fs::remove_file(&p.socket);
    let listener = UnixListener::bind(&p.socket)?;
    eprintln!("listening on {}", p.socket.display());
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let svc = svc.clone();
                thread::spawn(move || handle_client(s, svc));
            }
            Err(e) => eprintln!("accept failed: {e}"),
        }
    }
    Ok(())
}
