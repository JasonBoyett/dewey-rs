//! The interface both UIs code against.
//!
//! The UIs never touch the file system or the index. They call a `Library`, which in practice
//! is a `DaemonClient` talking to the daemon over its local socket. Both UI crates depend on this
//! trait and nothing else from the core, which keeps them comparable.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use crate::category::{Category, CategoryId};
use crate::error::{Error, Result};
use crate::protocol::{Event, FilePreview, HealthReport, Page, Request, Response, ScanReport, ServerMessage};
use crate::settings::Settings;
use crate::types::FileEntry;

/// Everything a UI can ask of the library.
pub trait Library: Send + Sync {
    fn file_types(&self, category: Option<CategoryId>) -> Result<Vec<String>>;
    fn filtered_page(&self, category: Option<CategoryId>, types: &[String], query: &str,
        offset: u64, limit: u64) -> Result<Page>;
    /// Ranked name search, optionally within one category. Empty query lists everything.
    fn search(&self, query: &str, category: Option<CategoryId>) -> Result<Vec<FileEntry>>;
    /// One page of a category, or of everything when `category` is None, plus the total.
    fn list_page(&self, category: Option<CategoryId>, offset: u64, limit: u64) -> Result<Page>;
    /// Every entry of a category. Fine for tests; UIs should page with `list_page`.
    fn list_category(&self, category: CategoryId) -> Result<Vec<FileEntry>> {
        Ok(self.list_page(Some(category), 0, u64::MAX)?.files)
    }
    fn settings(&self) -> Result<Settings>;
    /// Saves settings and relinks straight away. Returns what changed.
    fn update_settings(&self, settings: Settings) -> Result<ScanReport>;
    fn scan_now(&self) -> Result<ScanReport>;
    /// Stats every indexed file and repairs the map where it has drifted.
    fn health_check(&self) -> Result<HealthReport>;

    /// The start of a mapped file's contents.
    fn preview(&self, path: &Path) -> Result<FilePreview>;
    /// A live stream of library changes. The channel closes when the daemon goes away, and the
    /// UI should subscribe again after reconnecting.
    fn subscribe(&self) -> Result<Receiver<Event>>;

    /// The categories shown in the sidebar, taken from the current settings.
    fn categories(&self) -> Result<Vec<Category>> {
        Ok(self.settings()?.categories)
    }
}

/// A `Library` backed by the daemon's local socket. Each request opens its own connection, so a
/// client is cheap to clone and safe to share across threads.
#[derive(Debug, Clone)]
pub struct DaemonClient {
    socket: PathBuf,
}

impl DaemonClient {
    pub fn new(socket: impl Into<PathBuf>) -> Self {
        Self { socket: socket.into() }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    fn request(&self, req: Request) -> Result<Response> {
        let mut conn = transport::connect(&self.socket)?;
        transport::send(&mut conn, &req)?;
        let mut lines = transport::lines(conn)?;
        loop {
            match lines.next() {
                Some(Ok(ServerMessage::Response(r))) => return Ok(r),
                Some(Ok(ServerMessage::Event(_))) => continue,
                Some(Err(e)) => return Err(e),
                None => return Err(Error::Daemon("connection closed before a reply".into())),
            }
        }
    }
}

fn unexpected(what: &str, got: Response) -> Error {
    match got {
        Response::Error(msg) => Error::Daemon(msg),
        other => Error::Daemon(format!("expected {what}, got {other:?}")),
    }
}

impl Library for DaemonClient {
    fn file_types(&self, category: Option<CategoryId>) -> Result<Vec<String>> {
        match self.request(Request::FileTypes { category })? {
            Response::FileTypes(types) => Ok(types),
            other => Err(unexpected("file types", other)),
        }
    }

    fn filtered_page(&self, category: Option<CategoryId>, types: &[String], query: &str,
        offset: u64, limit: u64) -> Result<Page> {
        match self.request(Request::FilteredPage {
            category, types: types.to_vec(), query: query.to_owned(), offset, limit,
        })? {
            Response::Page(page) => Ok(page),
            other => Err(unexpected("a filtered page", other)),
        }
    }

    fn search(&self, query: &str, category: Option<CategoryId>) -> Result<Vec<FileEntry>> {
        match self.request(Request::Search { query: query.to_string(), category })? {
            Response::Files(f) => Ok(f),
            other => Err(unexpected("files", other)),
        }
    }

    fn list_page(&self, category: Option<CategoryId>, offset: u64, limit: u64) -> Result<Page> {
        match self.request(Request::ListCategory { category, offset, limit })? {
            Response::Page(p) => Ok(p),
            other => Err(unexpected("a page", other)),
        }
    }

    fn settings(&self) -> Result<Settings> {
        match self.request(Request::GetSettings)? {
            Response::Settings(s) => Ok(s),
            other => Err(unexpected("settings", other)),
        }
    }

    fn update_settings(&self, settings: Settings) -> Result<ScanReport> {
        match self.request(Request::UpdateSettings(settings))? {
            Response::Report(r) => Ok(r),
            other => Err(unexpected("a report", other)),
        }
    }

    fn scan_now(&self) -> Result<ScanReport> {
        match self.request(Request::ScanNow)? {
            Response::Report(r) => Ok(r),
            other => Err(unexpected("a report", other)),
        }
    }

    fn health_check(&self) -> Result<HealthReport> {
        match self.request(Request::HealthCheck)? {
            Response::Health(h) => Ok(h),
            other => Err(unexpected("a health report", other)),
        }
    }

    fn preview(&self, path: &Path) -> Result<FilePreview> {
        match self.request(Request::Preview { path: path.to_path_buf() })? {
            Response::Preview(p) => Ok(p),
            other => Err(unexpected("a preview", other)),
        }
    }

    fn subscribe(&self) -> Result<Receiver<Event>> {
        let mut conn = transport::connect(&self.socket)?;
        transport::send(&mut conn, &Request::Subscribe)?;
        let mut lines = transport::lines(conn)?;
        match lines.next() {
            Some(Ok(ServerMessage::Response(Response::Ok))) => {}
            Some(Ok(ServerMessage::Response(other))) => return Err(unexpected("ok", other)),
            Some(Ok(_)) => return Err(Error::Daemon("expected ok before events".into())),
            Some(Err(e)) => return Err(e),
            None => return Err(Error::Daemon("connection closed before subscribing".into())),
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for msg in lines {
                match msg {
                    Ok(ServerMessage::Event(ev)) => {
                        if tx.send(ev).is_err() {
                            return;
                        }
                    }
                    Ok(ServerMessage::Response(_)) => {}
                    Err(_) => return,
                }
            }
        });
        Ok(rx)
    }
}

#[cfg(unix)]
mod transport {
    use std::io::{BufRead, BufReader, Lines, Write};
    use std::os::unix::net::UnixStream;
    use std::path::Path;

    use crate::error::{Error, Result};
    use crate::protocol::{Request, ServerMessage};

    pub type Conn = UnixStream;

    pub fn connect(socket: &Path) -> Result<Conn> {
        UnixStream::connect(socket)
            .map_err(|e| Error::Daemon(format!("cannot reach the daemon at {}: {e}", socket.display())))
    }

    pub fn send(conn: &mut Conn, req: &Request) -> Result<()> {
        let line = serde_json::to_string(req)?;
        conn.write_all(line.as_bytes())?;
        conn.write_all(b"\n")?;
        Ok(())
    }

    /// Reads server messages one per line. Ends when the daemon closes the connection.
    pub fn lines(conn: Conn) -> Result<impl Iterator<Item = Result<ServerMessage>>> {
        let reader: Lines<BufReader<Conn>> = BufReader::new(conn).lines();
        Ok(reader.filter_map(|line| match line {
            Err(e) => Some(Err(Error::Io(e))),
            Ok(l) if l.trim().is_empty() => None,
            Ok(l) => Some(serde_json::from_str(&l).map_err(Error::from)),
        }))
    }
}

#[cfg(not(unix))]
mod transport {
    //! Windows named pipes are not built yet; the UIs get a clear error until they are.
    use std::path::Path;

    use crate::error::{Error, Result};
    use crate::protocol::{Request, ServerMessage};

    pub struct Conn;

    pub fn connect(_socket: &Path) -> Result<Conn> {
        Err(Error::Daemon("named pipes are not built yet".into()))
    }

    pub fn send(_conn: &mut Conn, _req: &Request) -> Result<()> {
        Err(Error::Daemon("named pipes are not built yet".into()))
    }

    pub fn lines(_conn: Conn) -> Result<std::iter::Empty<Result<ServerMessage>>> {
        Ok(std::iter::empty())
    }
}
