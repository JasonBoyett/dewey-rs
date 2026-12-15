//! The daemon's pieces, as a library so the protocol can be tested end to end.
//!
//! - `daemon`: the service wrapper and the event hub that fans events out to subscribers
//! - `watch`: the OS file watcher that turns file changes into scans
//! - `server`: the Unix socket server (Windows named pipes are not built yet)

pub mod daemon;
#[cfg(unix)]
pub mod server;
pub mod watch;
