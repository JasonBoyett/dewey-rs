//! The service: owns the file system, the index and the settings, and runs scans.
//! The UIs and the socket server talk to this and nothing else.

use std::collections::HashSet;

use crate::error::Result;
use crate::fs::FileSystem;
use crate::index::Index;
use crate::library::{self, Change};
use crate::protocol::{Event, Request, Response, ScanReport};
use crate::scan::{scan, ScanConfig};
use crate::settings::Settings;
use crate::types::FileEntry;

pub struct Dewey<F: FileSystem> {
    fs: F,
    index: Index,
    settings: Settings,
}

impl<F: FileSystem> Dewey<F> {
    /// Uses saved settings when there are any, otherwise `defaults`.
    pub fn open(fs: F, index: Index, defaults: Settings) -> Result<Self> {
        let settings = index.load_settings()?.unwrap_or(defaults);
        settings.validate()?;
        Ok(Self { fs, index, settings })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn fs(&self) -> &F {
        &self.fs
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    /// Full scan and reconcile. Safe to run at any time; a second run with nothing changed does nothing on disk.
    pub fn scan(&mut self) -> Result<(ScanReport, Vec<Event>)> {
        let cfg = ScanConfig::from_settings(&self.settings);
        let out = scan(&self.fs, &cfg);
        let old = self.index.entries()?;

        // Anything under a path we could not read stays as it was, rather than being unlinked.
        let scanned_ids: HashSet<String> = out.entries.iter().map(|e| e.id.key()).collect();
        let mut entries: Vec<FileEntry> = out.entries.clone();
        for o in &old {
            if !scanned_ids.contains(&o.id.key())
                && out.errored.iter().any(|p| o.original_path.starts_with(p))
            {
                entries.push(o.clone());
            }
        }

        let planned = library::plan(&self.settings.library_root, &self.settings.categories, &entries);
        let changes = library::diff(&old, &planned);
        self.index.replace_all(&planned)?;

        let created = changes.iter().filter(|c| matches!(c, Change::Added(_))).count() as u64;
        let removed = changes.iter().filter(|c| matches!(c, Change::Removed(_))).count() as u64;
        let mut events: Vec<Event> = changes.iter().map(to_event).collect();
        events.push(Event::ScanProgress {
            scanned: out.scanned,
            linked: planned.len() as u64,
        });
        events.push(Event::ScanFinished);

        let report = ScanReport {
            scanned: out.scanned,
            linked: planned.len() as u64,
            created,
            removed,
            errors: out.errors,
        };
        Ok((report, events))
    }

    /// Saves new settings and rebuilds the map straight away, so a layout change takes effect now.
    pub fn update_settings(&mut self, s: Settings) -> Result<(ScanReport, Vec<Event>)> {
        s.validate()?;
        self.index.save_settings(&s)?;
        self.settings = s;
        self.scan()
    }

    pub fn search(&self, query: &str, category: Option<crate::category::CategoryId>) -> Result<Vec<FileEntry>> {
        self.index.search(query, category, 200)
    }

    pub fn list_category(&self, category: crate::category::CategoryId) -> Result<Vec<FileEntry>> {
        self.index.list(Some(category))
    }

    /// Handles one request. Errors come back as `Response::Error`, never as a panic.
    pub fn handle(&mut self, req: Request) -> (Response, Vec<Event>) {
        let result: Result<(Response, Vec<Event>)> = match req {
            Request::Search { query, category } => self
                .search(&query, category)
                .map(|f| (Response::Files(f), vec![])),
            Request::ListCategory { category } => self
                .list_category(category)
                .map(|f| (Response::Files(f), vec![])),
            Request::GetSettings => Ok((Response::Settings(self.settings.clone()), vec![])),
            Request::UpdateSettings(s) => self
                .update_settings(s)
                .map(|(r, ev)| (Response::Report(r), ev)),
            Request::ScanNow => self.scan().map(|(r, ev)| (Response::Report(r), ev)),
            Request::Subscribe => Ok((Response::Ok, vec![])),
        };
        match result {
            Ok(pair) => pair,
            Err(e) => (Response::Error(e.to_string()), vec![]),
        }
    }
}

fn to_event(change: &Change) -> Event {
    match change {
        Change::Added(e) => Event::FileAdded(e.clone()),
        Change::Removed(id) => Event::FileRemoved(id.clone()),
        Change::Moved { id, new_path } => Event::FileMoved {
            id: id.clone(),
            new_path: new_path.clone(),
        },
    }
}
