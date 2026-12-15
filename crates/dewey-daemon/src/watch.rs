//! The OS file watcher. Changed paths are collected and settled for a short quiet period, then
//! handed to the daemon as one batch. A batch re-reads only those paths. A full scan runs only
//! when the OS reports that it lost events, since then the changed paths are unknown.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use dewey_core::watch::{is_relevant, Debouncer};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::daemon::Shared;

const QUIET: Duration = Duration::from_secs(2);
const MAX_WAIT: Duration = Duration::from_secs(30);
/// How long to sleep when nothing is pending.
const IDLE: Duration = Duration::from_secs(3600);

pub enum WatchMsg {
    Fs(notify::Result<Event>),
    /// Settings changed, so the watched roots may have changed too.
    Reconfigure,
}

/// Starts the watch thread. The returned sender lets the socket handler ask for a reconfigure.
pub fn spawn(svc: Shared) -> Sender<WatchMsg> {
    let (tx, rx) = std::sync::mpsc::channel();
    let thread_tx = tx.clone();
    std::thread::spawn(move || run(svc, rx, thread_tx));
    tx
}

fn run(svc: Shared, rx: Receiver<WatchMsg>, tx: Sender<WatchMsg>) {
    // The watcher is held for its side effect: dropping it stops the OS watch.
    let (mut _watcher, mut pairs) = build(&svc, tx.clone());
    let mut pending = Debouncer::new(QUIET, MAX_WAIT);
    let mut paths: BTreeSet<PathBuf> = BTreeSet::new();
    let mut lost_events = false;
    loop {
        let now = Instant::now();
        let timeout = pending
            .deadline()
            .map(|d| d.saturating_duration_since(now))
            .unwrap_or(IDLE);
        match rx.recv_timeout(timeout) {
            Ok(WatchMsg::Fs(Ok(event))) => {
                if event.need_rescan() {
                    lost_events = true;
                    pending.touch(Instant::now());
                } else if !matches!(event.kind, EventKind::Access(_)) {
                    let settings = svc.settings();
                    for raw in &event.paths {
                        let p = rebase(raw, &pairs);
                        if is_relevant(&p, &settings) {
                            paths.insert(p);
                            pending.touch(Instant::now());
                        }
                    }
                }
            }
            Ok(WatchMsg::Fs(Err(e))) => eprintln!("watch error: {e}"),
            Ok(WatchMsg::Reconfigure) => {
                (_watcher, pairs) = build(&svc, tx.clone());
                // The roots changed, so the old paths are not trusted: rescan in full.
                lost_events = true;
                pending.touch(Instant::now());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if pending.is_due(Instant::now()) {
            pending.clear();
            if lost_events {
                lost_events = false;
                paths.clear();
                match svc.scan() {
                    Ok(r) => eprintln!("full scan after lost events: {} linked", r.linked),
                    Err(e) => eprintln!("full scan failed: {e}"),
                }
            } else {
                let batch: Vec<PathBuf> = std::mem::take(&mut paths).into_iter().collect();
                match svc.apply_paths(&batch) {
                    Ok(r) => eprintln!(
                        "{} changed paths: {} linked, {} added, {} removed",
                        batch.len(),
                        r.linked,
                        r.created,
                        r.removed
                    ),
                    Err(e) => eprintln!("change batch failed: {e}"),
                }
            }
        }
    }
}

/// Builds a watcher over the current scan roots, plus each root's canonical form.
/// A root that cannot be watched is logged and skipped; the backstop scan still covers it.
fn build(svc: &Shared, tx: Sender<WatchMsg>) -> (Option<RecommendedWatcher>, Vec<(PathBuf, PathBuf)>) {
    let roots: Vec<PathBuf> = svc.settings().scan_roots;
    // FSEvents reports canonical paths (/tmp is really /private/tmp), so events need mapping
    // back onto the configured roots before they can be matched.
    let pairs: Vec<(PathBuf, PathBuf)> = roots
        .iter()
        .filter_map(|r| std::fs::canonicalize(r).ok().map(|c| (c, r.clone())))
        .collect();
    let mut watcher = match notify::recommended_watcher(move |res| {
        let _ = tx.send(WatchMsg::Fs(res));
    }) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("file watching unavailable: {e}");
            return (None, pairs);
        }
    };
    for root in &roots {
        if let Err(e) = watcher.watch(root, RecursiveMode::Recursive) {
            eprintln!("cannot watch {}: {e}", root.display());
        }
    }
    (Some(watcher), pairs)
}

/// Maps a canonical event path back onto the configured root it came from.
fn rebase(path: &Path, pairs: &[(PathBuf, PathBuf)]) -> PathBuf {
    for (canonical, configured) in pairs {
        if let Ok(rest) = path.strip_prefix(canonical) {
            return configured.join(rest);
        }
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_event_paths_map_back_to_configured_root() {
        let pairs = vec![(PathBuf::from("/private/tmp/h"), PathBuf::from("/tmp/h"))];
        assert_eq!(
            rebase(Path::new("/private/tmp/h/Downloads/a.pdf"), &pairs),
            PathBuf::from("/tmp/h/Downloads/a.pdf")
        );
        assert_eq!(rebase(Path::new("/other/x"), &pairs), PathBuf::from("/other/x"));
    }
}
