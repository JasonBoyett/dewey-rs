//! Shared logic for Dewey.
//!
//! Everything that touches disk goes through the `FileSystem` trait, so the scanner, planner,
//! reconciler and index can be tested with `MockFs` and no disk access. The UIs go through the
//! `Library` trait and never touch the disk directly.

pub mod actions;
pub mod category;
pub mod client;
pub mod code_detect;
pub mod error;
pub mod fs;
pub mod index;
pub mod layout;
pub mod library;
pub mod mock_fs;
pub mod naming;
pub mod paths;
pub mod protocol;
pub mod scan;
pub mod service;
pub mod settings;
pub mod time;
pub mod types;
pub mod watch;

pub use category::{default_categories, Category, CategoryId, CategorySettings, ViewMode};
pub use client::{DaemonClient, Library};
pub use code_detect::{classify_folder, FolderInfo, FolderVerdict, ProjectMarker};
pub use error::{Error, Result};
pub use fs::{FileSystem, RealFs};
pub use index::Index;
pub use layout::LayoutStrategy;
pub use paths::Locations;
pub use protocol::{Event, FilePreview, HealthReport, Page, Request, Response, ScanReport, ServerMessage};
pub use service::Dewey;
pub use settings::Settings;
pub use types::{EntryKind, FileEntry, FileId};
