//! The service wrapper. Every change to the library goes through here, and every event it
//! produces is published to the hub, so subscribers see scans and settings changes no matter
//! which client triggered them.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};

use dewey_core::error::Result;
use dewey_core::{
    Dewey, Event, FileSystem, HealthReport, RealFs, Request, Response, ScanReport, Settings,
};

/// The daemon in production.
pub type Shared = Arc<Daemon<RealFs>>;

/// Fans events out to every live subscriber. A subscriber whose receiver has gone is dropped
/// the next time something is published.
#[derive(Clone, Default)]
pub struct Hub {
    subs: Arc<Mutex<Vec<Sender<Event>>>>,
}

impl Hub {
    pub fn subscribe(&self) -> Receiver<Event> {
        let (tx, rx) = channel();
        lock(&self.subs).push(tx);
        rx
    }

    pub fn publish(&self, events: &[Event]) {
        if events.is_empty() {
            return;
        }
        lock(&self.subs).retain(|tx| events.iter().all(|e| tx.send(e.clone()).is_ok()));
    }

    pub fn subscriber_count(&self) -> usize {
        lock(&self.subs).len()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Daemon<F: FileSystem> {
    dewey: Mutex<Dewey<F>>,
    hub: Hub,
}

impl<F: FileSystem> Daemon<F> {
    pub fn new(dewey: Dewey<F>) -> Self {
        Self { dewey: Mutex::new(dewey), hub: Hub::default() }
    }

    pub fn hub(&self) -> &Hub {
        &self.hub
    }

    /// Handles one request and publishes whatever events it caused.
    pub fn handle(&self, req: Request) -> Response {
        let (response, events) = lock(&self.dewey).handle(req);
        self.hub.publish(&events);
        response
    }

    pub fn scan(&self) -> Result<ScanReport> {
        let (report, events) = lock(&self.dewey).scan()?;
        self.hub.publish(&events);
        Ok(report)
    }

    /// Re-reads only the given paths; the watcher's normal path.
    pub fn apply_paths(&self, paths: &[PathBuf]) -> Result<ScanReport> {
        let (report, events) = lock(&self.dewey).apply_paths(paths)?;
        self.hub.publish(&events);
        Ok(report)
    }

    pub fn health_check(&self) -> Result<HealthReport> {
        let (report, events) = lock(&self.dewey).health_check()?;
        self.hub.publish(&events);
        Ok(report)
    }

    pub fn settings(&self) -> Settings {
        lock(&self.dewey).settings().clone()
    }
}
