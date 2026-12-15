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
    /// One page of a category, or of everything when `category` is None.
    ListCategory { category: Option<CategoryId>, offset: u64, limit: u64 },
    FileTypes { category: Option<CategoryId> },
    FilteredPage {
        category: Option<CategoryId>,
        types: Vec<String>,
        query: String,
        offset: u64,
        limit: u64,
    },
    GetSettings,
    UpdateSettings(Settings),
    ScanNow,
    /// Stats every indexed file and repairs the map where it has drifted.
    HealthCheck,
    /// The start of a file in the library, for the preview pane. Only mapped files are read.
    Preview { path: PathBuf },
    /// Keeps the connection open and streams every `Event` until it closes.
    Subscribe,
}

/// The first part of a text file. Binary files and images have no text.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FilePreview {
    pub text: Option<String>,
    /// True when the file is longer than the text shown.
    pub truncated: bool,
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

/// What a health check found and fixed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealthReport {
    pub checked: u64,
    /// Files whose size or dates changed.
    pub updated: u64,
    /// Files whose original is gone.
    pub missing: u64,
    /// Paths where a different file now sits; the new file was re-scanned.
    pub replaced: u64,
    pub errors: Vec<String>,
}

/// A slice of the library plus the total it is taken from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub total: u64,
    pub files: Vec<FileEntry>,
}

/// Reply to one request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Response {
    FileTypes(Vec<String>),
    Ok,
    Files(Vec<FileEntry>),
    Page(Page),
    Health(HealthReport),
    Preview(FilePreview),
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
