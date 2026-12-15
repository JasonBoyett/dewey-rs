//! Core identity and record types shared by the scanner, index and protocol.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::category::CategoryId;
use crate::code_detect::ProjectMarker;

/// Stable OS identity. Inode numbers are only unique per volume, so the volume is part of the key.
/// The creation time guards against the OS reusing an ID after a delete.
///
/// `created` is unix seconds rather than `SystemTime` so records serialise cleanly.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileId {
    pub volume_id: u64,
    pub file_id: u128,
    pub created: i64,
}

impl FileId {
    /// String key used for the index primary key and for maps.
    pub fn key(&self) -> String {
        format!("{}:{}:{}", self.volume_id, self.file_id, self.created)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    /// A single file, linked on its own.
    File,
    /// A whole code project folder, linked as one unit.
    Project(ProjectMarker),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub id: FileId,
    pub kind: EntryKind,
    pub original_path: PathBuf,
    /// Empty until the entry has been planned into the library.
    pub link_path: PathBuf,
    /// Link display name (clash-free). Empty until planned.
    pub name: String,
    pub category: CategoryId,
    pub size: u64,
    pub modified: i64,
    pub is_cloud_only: bool,
}
