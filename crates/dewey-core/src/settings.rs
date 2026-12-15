//! User settings. Stored as JSON in the index database.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::category::{default_categories, Category};
use crate::error::{Error, Result};

/// Hourly by default. Settings saved before this field existed load with this value.
pub fn default_health_check_secs() -> u64 {
    60 * 60
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub scan_roots: Vec<PathBuf>,
    pub exclusions: Vec<PathBuf>,
    /// Skip dot-folders and dot-files. Default on; the spec leaves this open.
    pub skip_hidden: bool,
    pub categories: Vec<Category>,
    /// Full scan interval: the slow backstop for anything the watcher missed.
    pub scan_interval_secs: u64,
    /// How often every indexed file is checked against the disk.
    #[serde(default = "default_health_check_secs")]
    pub health_check_secs: u64,
    pub library_root: PathBuf,
    pub show_home_shortcut: bool,
}

impl Settings {
    /// Defaults for a user's home folder, with the platform's app-data folders excluded.
    pub fn defaults(home: &Path, library_root: &Path) -> Self {
        let mut exclusions = Vec::new();
        if cfg!(target_os = "macos") {
            exclusions.push(home.join("Library"));
        }
        if cfg!(windows) {
            exclusions.push(home.join("AppData"));
        }
        Self {
            scan_roots: vec![home.to_path_buf()],
            exclusions,
            skip_hidden: true,
            categories: default_categories(),
            scan_interval_secs: 24 * 60 * 60,
            health_check_secs: default_health_check_secs(),
            library_root: library_root.to_path_buf(),
            show_home_shortcut: false,
        }
    }

    pub fn validate(&self) -> Result<()> {
        let invalid = |m: &str| Err(Error::Invalid(m.to_string()));
        if !self.library_root.is_absolute() {
            return invalid("library root must be an absolute path");
        }
        if self.scan_roots.is_empty() {
            return invalid("at least one scan root is needed");
        }
        if self.scan_roots.iter().any(|r| !r.is_absolute()) {
            return invalid("scan roots must be absolute paths");
        }
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for c in &self.categories {
            if !ids.insert(c.id) {
                return Err(Error::Invalid(format!("duplicate category id {}", c.id.0)));
            }
            if c.name.trim().is_empty() || c.name.contains('/') {
                return Err(Error::Invalid(format!("bad category name {:?}", c.name)));
            }
            if !names.insert(c.name.to_lowercase()) {
                return Err(Error::Invalid(format!("duplicate category name {}", c.name)));
            }
        }
        Ok(())
    }
}
