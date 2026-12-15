//! Messages between the daemon and the UIs. Each message is one line of JSON.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::category::CategoryId;
use crate::settings::Settings;
use crate::types::{FileEntry, FileId};

/// Sent by the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Search { query: String, category: Option<CategoryId> },
    ListCategory { category: CategoryId },
    GetSettings,
    UpdateSettings(Settings),
    ScanNow,
    /// Keeps the connection open and streams every `Event` until it closes.
    Subscribe,
}

/// Pushed by the daemon as the library changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    FileAdded(FileEntry),
    FileRemoved(FileId),
    FileMoved { id: FileId, new_path: PathBuf },
    ScanProgress { scanned: u64, linked: u64 },
    ScanFinished,
}

/// Summary of one scan or settings change.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanReport {
    pub scanned: u64,
    pub linked: u64,
    pub created: u64,
    pub removed: u64,
    pub errors: Vec<String>,
}

/// Reply to one request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Response {
    Ok,
    Files(Vec<FileEntry>),
    Settings(Settings),
    Report(ScanReport),
    Error(String),
}

/// One line from the daemon: zero or more events, then exactly one response per request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    Event(Event),
    Response(Response),
}
