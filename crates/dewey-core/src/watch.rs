//! Pure pieces of file watching: deciding which events matter, and batching bursts of them
//! into one scan. The OS watcher itself lives in the daemon.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::settings::Settings;

/// Names that prove a project. A change to one of these can turn a folder into a project,
/// so they are relevant even though they are hidden.
const MARKER_NAMES: &[&str] = &[".git"];

/// Whether a change at `path` could affect the library.
///
/// Ignored: anything inside the library (our own links), inside an excluded folder, outside
/// every scan root, or inside a hidden folder when hidden files are skipped. Hidden folders
/// are skipped because the scanner skips them too.
pub fn is_relevant(path: &Path, s: &Settings) -> bool {
    if path.starts_with(&s.library_root) {
        return false;
    }
    if s.exclusions.iter().any(|x| path.starts_with(x)) {
        return false;
    }
    let Some(root) = s.scan_roots.iter().find(|r| path.starts_with(r)) else {
        return false;
    };
    if !s.skip_hidden {
        return true;
    }
    let rel = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let last = parts.len().saturating_sub(1);
    for (i, part) in parts.iter().enumerate() {
        if part.starts_with('.') {
            let is_marker_leaf = i == last && MARKER_NAMES.contains(&part.as_str());
            if !is_marker_leaf {
                return false;
            }
        }
    }
    true
}

/// Collapses a burst of events into one pending scan.
///
/// A scan is due once events have been quiet for `quiet`, or once the first pending event is
/// `max` old, so a constant stream of changes cannot postpone the scan forever.
#[derive(Debug, Clone)]
pub struct Debouncer {
    quiet: Duration,
    max: Duration,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Debouncer {
    pub fn new(quiet: Duration, max: Duration) -> Self {
        Self { quiet, max, first: None, last: None }
    }

    /// Records a relevant event at `now`.
    pub fn touch(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    pub fn is_pending(&self) -> bool {
        self.last.is_some()
    }

    pub fn is_due(&self, now: Instant) -> bool {
        match (self.first, self.last) {
            (Some(first), Some(last)) => {
                now.saturating_duration_since(last) >= self.quiet
                    || now.saturating_duration_since(first) >= self.max
            }
            _ => false,
        }
    }

    /// When to wake up to check again. None when nothing is pending.
    pub fn deadline(&self) -> Option<Instant> {
        match (self.first, self.last) {
            (Some(first), Some(last)) => Some((last + self.quiet).min(first + self.max)),
            _ => None,
        }
    }

    pub fn clear(&mut self) {
        self.first = None;
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category::default_categories;
    use std::path::PathBuf;

    fn settings() -> Settings {
        Settings {
            scan_roots: vec![PathBuf::from("/home/mom")],
            exclusions: vec![PathBuf::from("/home/mom/Private")],
            skip_hidden: true,
            categories: default_categories(),
            scan_interval_secs: 86_400,
            health_check_secs: 3_600,
            library_root: PathBuf::from("/home/mom/.lib"),
            show_home_shortcut: false,
        }
    }

    #[test]
    fn ordinary_files_are_relevant() {
        let s = settings();
        assert!(is_relevant(Path::new("/home/mom/Downloads/a.pdf"), &s));
        assert!(is_relevant(Path::new("/home/mom/projects/app/src/main.rs"), &s));
    }

    #[test]
    fn library_and_exclusions_are_ignored() {
        let s = settings();
        assert!(!is_relevant(Path::new("/home/mom/.lib/Code/app"), &s));
        assert!(!is_relevant(Path::new("/home/mom/Private/diary.txt"), &s));
    }

    #[test]
    fn outside_scan_roots_is_ignored() {
        assert!(!is_relevant(Path::new("/var/log/system.log"), &settings()));
    }

    #[test]
    fn hidden_paths_are_ignored_except_git_markers() {
        let s = settings();
        assert!(!is_relevant(Path::new("/home/mom/.bashrc"), &s));
        assert!(!is_relevant(Path::new("/home/mom/app/.git/HEAD"), &s));
        assert!(is_relevant(Path::new("/home/mom/app/.git"), &s));
    }

    #[test]
    fn hidden_paths_are_relevant_when_not_skipped() {
        let mut s = settings();
        s.skip_hidden = false;
        assert!(is_relevant(Path::new("/home/mom/.bashrc"), &s));
    }

    #[test]
    fn debouncer_waits_for_quiet() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(Duration::from_secs(2), Duration::from_secs(30));
        assert!(!d.is_pending());
        d.touch(t0);
        d.touch(t0 + Duration::from_secs(1));
        assert!(!d.is_due(t0 + Duration::from_secs(2)));
        assert!(d.is_due(t0 + Duration::from_secs(3)));
        d.clear();
        assert!(!d.is_due(t0 + Duration::from_secs(100)));
    }

    #[test]
    fn debouncer_cannot_be_starved() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(Duration::from_secs(2), Duration::from_secs(30));
        let mut t = t0;
        while t < t0 + Duration::from_secs(29) {
            d.touch(t);
            t += Duration::from_millis(500);
        }
        assert!(!d.is_due(t));
        d.touch(t0 + Duration::from_secs(30));
        assert!(d.is_due(t0 + Duration::from_secs(30)));
    }

    #[test]
    fn deadline_is_the_earlier_limit() {
        let t0 = Instant::now();
        let mut d = Debouncer::new(Duration::from_secs(2), Duration::from_secs(30));
        assert_eq!(d.deadline(), None);
        d.touch(t0);
        assert_eq!(d.deadline(), Some(t0 + Duration::from_secs(2)));
    }
}
