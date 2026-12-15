//! Where Dewey keeps things on this machine. Shared by the daemon and the UIs.

use std::path::PathBuf;

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    pub home: PathBuf,
    /// The library folder of symlinks, `.dewey` inside the platform data directory.
    pub library: PathBuf,
    pub index: PathBuf,
    /// The daemon's local socket.
    pub socket: PathBuf,
}

impl Locations {
    pub fn resolve() -> Result<Self> {
        let base = directories::BaseDirs::new()
            .ok_or_else(|| Error::Invalid("could not find the home directory".into()))?;
        let state = base.data_dir().join("dewey-daemon");
        Ok(Self {
            home: base.home_dir().to_path_buf(),
            library: base.data_dir().join(".dewey"),
            index: state.join("index.sqlite"),
            socket: state.join("daemon.sock"),
        })
    }
}
