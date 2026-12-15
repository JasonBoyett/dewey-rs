//! Incremental updates and health checks. The point of these tests is what is NOT touched:
//! a change re-reads only the path that changed, and a health check reads no folders at all.

use std::path::{Path, PathBuf};

use dewey_core::mock_fs::MockFs;
use dewey_core::{Dewey, Event, Index, Settings};

const HOME: &str = "/home/mom";
const LIB: &str = "/data/dewey";

fn home() -> MockFs {
    MockFs::builder()
        .home(HOME)
        .library_root(LIB)
        .file("Downloads/resume.pdf")
        .file("Documents/Work/resume.pdf")
        .dir("projects/newapp/src")
        .file("projects/newapp/src/main.rs")
        .build()
}

fn dewey(fs: MockFs) -> Dewey<MockFs> {
    let index = Index::open_in_memory().unwrap();
    let defaults = Settings::defaults(Path::new(HOME), Path::new(LIB));
    let mut d = Dewey::open(fs, index, defaults).unwrap();
    d.scan().unwrap();
    d.fs().reset_log();
    d
}

fn original_of(d: &Dewey<MockFs>, name: &str) -> Option<PathBuf> {
    d.index()
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.name == name)
        .map(|e| e.original_path)
}

fn count(events: &[Event], pick: fn(&Event) -> bool) -> usize {
    events.iter().filter(|e| pick(e)).count()
}

#[test]
fn a_new_file_is_added_and_nothing_else_is_read() {
    let mut d = dewey(home());
    d.fs().add_file(format!("{HOME}/Downloads/notes.txt"));
    let (_, events) = d
        .apply_paths(&[PathBuf::from(format!("{HOME}/Downloads/notes.txt"))])
        .unwrap();
    assert_eq!(count(&events, |e| matches!(e, Event::FileAdded(_))), 1);
    assert!(matches!(events.last(), Some(Event::ScanFinished)));
    assert!(original_of(&d, "notes.txt").is_some());
    // A file change reads no folder at all.
    assert!(d.fs().read_dirs().is_empty(), "read {:?}", d.fs().read_dirs());
    assert!(d.fs().writes().is_empty());
}

#[test]
fn a_new_folder_is_walked_alone() {
    let mut d = dewey(home());
    d.fs().add_dir(format!("{HOME}/projects/other/src"));
    d.fs().add_file(format!("{HOME}/projects/other/src/lib.rs"));
    d.apply_paths(&[PathBuf::from(format!("{HOME}/projects/other"))]).unwrap();
    // Only the new subtree was read, never the rest of home.
    let reads = d.fs().read_dirs();
    assert!(!reads.is_empty());
    assert!(reads.iter().all(|r| r.starts_with(format!("{HOME}/projects/other"))), "{reads:?}");
}

#[test]
fn a_deleted_file_is_removed_with_one_event() {
    let mut d = dewey(home());
    d.fs().delete(format!("{HOME}/Downloads/resume.pdf"));
    let (_, events) = d
        .apply_paths(&[PathBuf::from(format!("{HOME}/Downloads/resume.pdf"))])
        .unwrap();
    // The deleted file is removed. The other resume loses its clash prefix, so its row is
    // removed and re-added under the plain name: two removals and one addition in all.
    assert_eq!(count(&events, |e| matches!(e, Event::FileRemoved(_))), 2);
    assert_eq!(count(&events, |e| matches!(e, Event::FileAdded(_))), 1);
    assert!(original_of(&d, "Work - resume.pdf").is_none());
    assert_eq!(
        original_of(&d, "resume.pdf"),
        Some(PathBuf::from(format!("{HOME}/Documents/Work/resume.pdf")))
    );
}

#[test]
fn a_git_marker_turns_a_folder_into_a_project() {
    let mut d = dewey(home());
    // Before: main.rs is a stray source file in Code.
    assert!(original_of(&d, "main.rs").is_some());
    d.fs().add_dir(format!("{HOME}/projects/newapp/.git"));
    d.apply_paths(&[PathBuf::from(format!("{HOME}/projects/newapp/.git"))]).unwrap();
    // After: the folder is one project entry and the stray file is gone.
    assert!(original_of(&d, "main.rs").is_none());
    assert_eq!(original_of(&d, "newapp"), Some(PathBuf::from(format!("{HOME}/projects/newapp"))));
}

#[test]
fn a_change_inside_a_project_is_ignored() {
    let mut d = dewey(home());
    d.fs().add_dir(format!("{HOME}/projects/newapp/.git"));
    d.apply_paths(&[PathBuf::from(format!("{HOME}/projects/newapp/.git"))]).unwrap();
    d.fs().reset_log();
    d.fs().add_file(format!("{HOME}/projects/newapp/src/extra.rs"));
    let (_, events) = d
        .apply_paths(&[PathBuf::from(format!("{HOME}/projects/newapp/src/extra.rs"))])
        .unwrap();
    assert_eq!(count(&events, |e| matches!(e, Event::FileAdded(_))), 0);
    assert!(original_of(&d, "extra.rs").is_none());
}

#[test]
fn a_change_that_does_not_alter_the_map_emits_no_changes() {
    let mut d = dewey(home());
    let path = PathBuf::from(format!("{HOME}/Downloads/resume.pdf"));
    let (_, events) = d.apply_paths(std::slice::from_ref(&path)).unwrap();
    assert_eq!(count(&events, |e| matches!(e, Event::FileAdded(_) | Event::FileRemoved(_) | Event::FileMoved { .. })), 0);
}

#[test]
fn health_check_reads_no_folders_and_drops_gone_files() {
    let mut d = dewey(home());
    d.fs().delete(format!("{HOME}/Downloads/resume.pdf"));
    let (report, events) = d.health_check().unwrap();
    assert_eq!(report.missing, 1);
    // The gone file is removed, and its clashing sibling is renamed: see the test above.
    assert_eq!(count(&events, |e| matches!(e, Event::FileRemoved(_))), 2);
    assert!(d.fs().read_dirs().is_empty(), "health checks stat rows, they do not walk");
    assert!(d.fs().writes().is_empty());
}

#[test]
fn health_check_on_a_healthy_map_changes_nothing() {
    let mut d = dewey(home());
    let (report, events) = d.health_check().unwrap();
    assert_eq!(report.missing + report.replaced + report.updated, 0);
    assert!(events.iter().all(|e| matches!(e, Event::ScanFinished | Event::ScanProgress { .. })));
    assert!(d.fs().writes().is_empty());
}

#[test]
fn health_check_finds_a_replaced_file_and_maps_the_new_one() {
    let mut d = dewey(home());
    let path = format!("{HOME}/Downloads/resume.pdf");
    let before = original_of(&d, "Downloads - resume.pdf");
    assert!(before.is_some());
    // Same path, new file: a different identity.
    d.fs().delete(&path);
    d.fs().add_file(&path);
    let (report, events) = d.health_check().unwrap();
    assert_eq!(report.replaced, 1);
    assert!(events.iter().any(|e| matches!(e, Event::FileAdded(_))));
    assert!(original_of(&d, "resume.pdf").is_some() || original_of(&d, "Downloads - resume.pdf").is_some());
}
