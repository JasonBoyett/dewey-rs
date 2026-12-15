//! The service: owns the file system, the index and the settings. Every change to the library
//! is a diff against the index, and only the rows that changed are written.
//!
//! Three ways in:
//! - `apply_paths`: the watcher hands over the paths that changed; only those are re-read.
//! - `health_check`: a periodic pass that stats each indexed file and repairs drift.
//! - `scan`: a full walk of the scan roots, the slow backstop.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::category::CategoryId;
use crate::code_detect::is_marker_name;
use crate::error::{Error, Result};
use crate::fs::FileSystem;
use crate::index::Index;
use crate::library::{self, Change};
use crate::protocol::{Event, FilePreview, HealthReport, Page, Request, Response, ScanReport};
use crate::scan::{scan, scan_paths, ScanConfig};
use crate::settings::Settings;
use crate::types::{EntryKind, FileEntry};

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

    /// Full walk of the scan roots, reconciled against the index.
    pub fn scan(&mut self) -> Result<(ScanReport, Vec<Event>)> {
        let cfg = ScanConfig::from_settings(&self.settings);
        let out = scan(&self.fs, &cfg);
        let old = self.index.entries()?;

        // Anything under a path we could not read stays as it was, rather than being dropped.
        let scanned_ids: HashSet<String> = out.entries.iter().map(|e| e.id.key()).collect();
        let mut entries = out.entries.clone();
        for o in &old {
            if !scanned_ids.contains(&o.id.key())
                && out.errored.iter().any(|p| o.original_path.starts_with(p))
            {
                entries.push(o.clone());
            }
        }

        let (events, total) = self.commit(&old, &entries)?;
        let report = ScanReport {
            scanned: out.scanned,
            linked: total,
            created: count_added(&events),
            removed: count_removed(&events),
            errors: out.errors,
        };
        Ok((report, finish(events, out.scanned, total)))
    }

    /// Re-reads only the given paths and applies what changed. A folder is walked as a subtree,
    /// a file is classified on its own, and a path that no longer exists drops out of the map.
    pub fn apply_paths(&mut self, paths: &[PathBuf]) -> Result<(ScanReport, Vec<Event>)> {
        let cfg = ScanConfig::from_settings(&self.settings);
        let old = self.index.entries()?;

        // A change inside a project is the project's business: the project is one entry.
        let inside_project = |p: &Path| {
            old.iter().any(|e| {
                matches!(e.kind, EntryKind::Project(_))
                    && p.starts_with(&e.original_path)
                    && p != e.original_path
            })
        };
        let mut targets: Vec<PathBuf> = Vec::new();
        for p in paths {
            if inside_project(p) {
                continue;
            }
            // A marker changing (a `.git` appearing, say) changes the kind of its folder.
            let target = match p.file_name().map(|n| n.to_string_lossy()) {
                Some(name) if is_marker_name(&name) => p.parent().unwrap_or(p).to_path_buf(),
                _ => p.clone(),
            };
            if !targets.contains(&target) {
                targets.push(target);
            }
        }

        let out = scan_paths(&self.fs, &cfg, &targets);
        // Rows under a target are replaced by what the scan found, except where the scan
        // could not read the target: those rows stay as they were.
        let mut entries: Vec<FileEntry> = old
            .iter()
            .filter(|e| {
                !targets.iter().any(|t| e.original_path.starts_with(t))
                    || out.errored.iter().any(|x| e.original_path.starts_with(x))
            })
            .cloned()
            .collect();
        entries.extend(out.entries.clone());

        let (events, total) = self.commit(&old, &entries)?;
        let report = ScanReport {
            scanned: out.scanned,
            linked: total,
            created: count_added(&events),
            removed: count_removed(&events),
            errors: out.errors,
        };
        Ok((report, finish(events, out.scanned, total)))
    }

    /// Stats every indexed file. Gone files leave the map, changed files are refreshed, and a
    /// path where a different file now sits is re-scanned. Reads one stat per row, not a walk.
    pub fn health_check(&mut self) -> Result<(HealthReport, Vec<Event>)> {
        let old = self.index.entries()?;
        let mut report = HealthReport {
            checked: old.len() as u64,
            ..HealthReport::default()
        };
        let mut entries = Vec::with_capacity(old.len());
        let mut replaced = Vec::new();

        for e in &old {
            match self.fs.metadata(&e.original_path) {
                Ok(m) if m.id == e.id => {
                    if e.kind == EntryKind::File && !crate::scan::valid_document(&self.fs, &e.original_path, &m) {
                        report.replaced += 1;
                        continue;
                    }
                    let mut fresh = e.clone();
                    if matches!(e.kind, EntryKind::File) {
                        fresh.size = m.size;
                        fresh.modified = m.modified;
                        fresh.is_cloud_only = m.is_cloud_only;
                    }
                    if fresh != *e {
                        report.updated += 1;
                    }
                    entries.push(fresh);
                }
                Ok(_) => {
                    report.replaced += 1;
                    replaced.push(e.original_path.clone());
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => report.missing += 1,
                Err(err) => {
                    report.errors.push(format!("{}: {}", e.original_path.display(), err));
                    entries.push(e.clone());
                }
            }
        }

        let (mut events, _) = self.commit(&old, &entries)?;
        if !replaced.is_empty() {
            // The new file at a replaced path is mapped now, rather than waiting for a scan.
            let (_, more) = self.apply_paths(&replaced)?;
            events.extend(more);
        }
        Ok((report, events))
    }

    /// Saves new settings and rebuilds the map straight away, so a layout change takes effect now.
    pub fn update_settings(&mut self, s: Settings) -> Result<(ScanReport, Vec<Event>)> {
        s.validate()?;
        self.index.save_settings(&s)?;
        self.settings = s;
        self.scan()
    }

    pub fn search(&self, query: &str, category: Option<CategoryId>) -> Result<Vec<FileEntry>> {
        self.index.search(query, category, 200)
    }

    /// Reads the start of a mapped file. Anything the library does not map is refused, so the
    /// preview cannot be used to read arbitrary files.
    pub fn preview(&self, path: &Path) -> Result<FilePreview> {
        if !self.index.is_indexed(path)? {
            return Err(Error::Invalid(format!("not in the library: {}", path.display())));
        }
        const LIMIT: usize = 16 * 1024;
        let mut file = std::fs::File::open(path)?;
        let mut buf = vec![0u8; LIMIT + 1];
        let mut filled = 0;
        while filled < buf.len() {
            let n = std::io::Read::read(&mut file, &mut buf[filled..])?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        let truncated = filled > LIMIT;
        buf.truncate(filled.min(LIMIT));
        // A NUL byte in the first part means binary: show no text.
        if buf.iter().take(1024).any(|&b| b == 0) {
            return Ok(FilePreview { text: None, truncated });
        }
        Ok(FilePreview {
            text: Some(String::from_utf8_lossy(&buf).into_owned()),
            truncated,
        })
    }

    pub fn list_category(&self, category: CategoryId) -> Result<Vec<FileEntry>> {
        self.index.list(Some(category))
    }

    /// Plans names and layout for `entries`, diffs against `old`, and writes only the rows that
    /// changed. Returns the events and the total number of entries in the map.
    fn commit(&mut self, old: &[FileEntry], entries: &[FileEntry]) -> Result<(Vec<Event>, u64)> {
        let planned = library::plan(&self.settings.library_root, &self.settings.categories, entries);
        let changes = library::diff(old, &planned);

        let planned_keys: HashSet<String> = planned.iter().map(|e| e.id.key()).collect();
        let removed: Vec<String> = old
            .iter()
            .map(|e| e.id.key())
            .filter(|k| !planned_keys.contains(k))
            .collect();
        let old_by: HashMap<String, &FileEntry> = old.iter().map(|e| (e.id.key(), e)).collect();
        let upserts: Vec<FileEntry> = planned
            .iter()
            .filter(|n| !matches!(old_by.get(&n.id.key()), Some(o) if *o == *n))
            .cloned()
            .collect();

        self.index.apply(&removed, &upserts)?;
        let events = changes.iter().map(to_event).collect();
        Ok((events, planned.len() as u64))
    }

    /// Handles one request. Errors come back as `Response::Error`, never as a panic.
    pub fn handle(&mut self, req: Request) -> (Response, Vec<Event>) {
        let result: Result<(Response, Vec<Event>)> = match req {
            Request::FileTypes { category } => self.index.file_types(category)
                .map(|types| (Response::FileTypes(types), vec![])),
            Request::FilteredPage { category, types, query, offset, limit } => self.index
                .filtered_page(category, &types, &query, offset, limit)
                .map(|page| (Response::Page(page), vec![])),
            Request::Search { query, category } => self
                .search(&query, category)
                .map(|f| (Response::Files(f), vec![])),
            Request::ListCategory { category, offset, limit } => {
                let page = self.index.count(category).and_then(|total| {
                    Ok(Page {
                        total,
                        files: self.index.page(category, offset, limit)?,
                    })
                });
                page.map(|p| (Response::Page(p), vec![]))
            }
            Request::GetSettings => Ok((Response::Settings(self.settings.clone()), vec![])),
            Request::UpdateSettings(s) => self
                .update_settings(s)
                .map(|(r, ev)| (Response::Report(r), ev)),
            Request::ScanNow => self.scan().map(|(r, ev)| (Response::Report(r), ev)),
            Request::HealthCheck => self
                .health_check()
                .map(|(r, ev)| (Response::Health(r), ev)),
            Request::Preview { path } => self
                .preview(&path)
                .map(|p| (Response::Preview(p), vec![])),
            Request::Subscribe => Ok((Response::Ok, vec![])),
        };
        match result {
            Ok(pair) => pair,
            Err(e) => (Response::Error(e.to_string()), vec![]),
        }
    }
}

/// Adds the progress and finish events that close every batch the UI waits for.
fn finish(mut events: Vec<Event>, scanned: u64, linked: u64) -> Vec<Event> {
    events.push(Event::ScanProgress { scanned, linked });
    events.push(Event::ScanFinished);
    events
}

fn count_added(events: &[Event]) -> u64 {
    events.iter().filter(|e| matches!(e, Event::FileAdded(_))).count() as u64
}

fn count_removed(events: &[Event]) -> u64 {
    events.iter().filter(|e| matches!(e, Event::FileRemoved(_))).count() as u64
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
