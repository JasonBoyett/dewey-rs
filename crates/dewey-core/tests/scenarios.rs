//! End-to-end scenarios against the in-memory file system.

use std::path::{Path, PathBuf};

use dewey_core::mock_fs::{MockFs, Write};
use dewey_core::{Dewey, Event, Index, LayoutStrategy, Request, Response, Settings};

const HOME: &str = "/home/mom";
const LIB: &str = "/data/dewey";

/// A messy home folder modelled on a real poor-file-hygiene user.
fn messy_home() -> MockFs {
    MockFs::builder()
        .home(HOME)
        .library_root(LIB)
        .file("Downloads/resume.pdf")
        .file("Documents/Work/resume.pdf")
        .file("Desktop/IMG_2041.HEIC")
        .created("2024-06-01")
        .cloud_only("Documents/taxes-2023.pdf")
        .dir("projects/dewey")
        .with(".git")
        .with("Cargo.toml")
        .file("projects/dewey/src/main.rs")
        .file("Downloads/stray.js")
        .dir("Vault")
        .denied("Vault")
        .build()
}

fn dewey(fs: MockFs) -> Dewey<MockFs> {
    let index = Index::open_in_memory().unwrap();
    let defaults = Settings::defaults(Path::new(HOME), Path::new(LIB));
    Dewey::open(fs, index, defaults).unwrap()
}

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

#[test]
fn messy_home_is_linked_by_category() {
    let mut d = dewey(messy_home());
    let (report, events) = d.scan().unwrap();
    assert!(report.errors.iter().any(|e| e.contains("Vault")), "denied folder reported");
    assert!(matches!(events.last(), Some(Event::ScanFinished)));

    let fs = d.fs();
    // Name clash: both resumes are prefixed with their source folder, then bucketed by letter.
    assert_eq!(
        fs.link_target(p(&format!("{LIB}/Documents/D/Downloads - resume.pdf"))),
        Some(p(&format!("{HOME}/Downloads/resume.pdf")))
    );
    assert_eq!(
        fs.link_target(p(&format!("{LIB}/Documents/W/Work - resume.pdf"))),
        Some(p(&format!("{HOME}/Documents/Work/resume.pdf")))
    );
    // Images are grouped by creation year.
    assert_eq!(
        fs.link_target(p(&format!("{LIB}/Images/2024/IMG_2041.HEIC"))),
        Some(p(&format!("{HOME}/Desktop/IMG_2041.HEIC")))
    );
    // The project is linked whole, and its inner files are not linked one by one.
    assert_eq!(
        fs.link_target(p(&format!("{LIB}/Code/dewey"))),
        Some(p(&format!("{HOME}/projects/dewey")))
    );
    assert!(!fs.is_link(p(&format!("{LIB}/Code/main.rs"))));
    // A lone loose source file is a stray, linked into Code on its own.
    assert_eq!(
        fs.link_target(p(&format!("{LIB}/Code/stray.js"))),
        Some(p(&format!("{HOME}/Downloads/stray.js")))
    );
}

#[test]
fn cloud_only_files_are_indexed_with_flag() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let hits = d.search("taxes", None).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].is_cloud_only);
}

#[test]
fn originals_are_never_written_and_rescan_is_a_no_op() {
    // MockFs panics on any write outside the library, so a clean run proves originals are untouched.
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let after_first = d.fs().writes().len();
    assert!(after_first > 0);
    d.scan().unwrap();
    assert_eq!(d.fs().writes().len(), after_first, "second scan must change nothing on disk");
}

#[test]
fn deleted_file_loses_its_link() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let link = p(&format!("{LIB}/Code/stray.js"));
    assert!(d.fs().is_link(&link));
    d.fs().delete(format!("{HOME}/Downloads/stray.js"));
    let (_, events) = d.scan().unwrap();
    assert!(!d.fs().is_link(&link));
    assert!(events.iter().any(|e| matches!(e, Event::FileRemoved(_))));
}

#[test]
fn moved_file_within_watched_folders_keeps_its_identity() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let old_link = p(&format!("{LIB}/Images/2024/IMG_2041.HEIC"));
    d.fs().move_to(format!("{HOME}/Desktop/IMG_2041.HEIC"), format!("{HOME}/Documents/IMG_2041.HEIC"));
    let (_, events) = d.scan().unwrap();
    // Same name and creation year, so the link stays put and only its source changes.
    assert_eq!(
        d.fs().link_target(&old_link),
        Some(p(&format!("{HOME}/Documents/IMG_2041.HEIC")))
    );
    assert!(events.iter().any(|e| matches!(e, Event::FileMoved { .. })));
}

#[test]
fn renamed_file_relinks_under_new_name() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    d.fs().move_to(format!("{HOME}/Downloads/resume.pdf"), format!("{HOME}/Downloads/CV.pdf"));
    d.scan().unwrap();
    assert!(!d.fs().is_link(p(&format!("{LIB}/Documents/D/Downloads - resume.pdf"))));
    // With the clash gone, both files get plain names.
    assert_eq!(
        d.fs().link_target(p(&format!("{LIB}/Documents/C/CV.pdf"))),
        Some(p(&format!("{HOME}/Downloads/CV.pdf")))
    );
}

#[test]
fn unreadable_folder_keeps_its_existing_links() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let link = p(&format!("{LIB}/Documents/W/Work - resume.pdf"));
    assert!(d.fs().is_link(&link));
    d.fs().deny(format!("{HOME}/Documents/Work"));
    d.scan().unwrap();
    assert!(d.fs().is_link(&link), "a permission error must not unlink files");
}

#[test]
fn changing_a_layout_relinks_straight_away() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let mut s = d.settings().clone();
    let docs = s.categories.iter_mut().find(|c| c.name == "Documents").unwrap();
    docs.settings.layout = LayoutStrategy::Flat;
    d.update_settings(s).unwrap();
    assert!(!d.fs().is_link(p(&format!("{LIB}/Documents/D/Downloads - resume.pdf"))));
    assert!(d.fs().is_link(p(&format!("{LIB}/Documents/Downloads - resume.pdf"))));
}

#[test]
fn disabling_a_category_removes_its_links() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let mut s = d.settings().clone();
    s.categories.iter_mut().find(|c| c.name == "Images").unwrap().settings.enabled = false;
    d.update_settings(s).unwrap();
    assert!(d.fs().all_links().iter().all(|l| !l.starts_with(format!("{LIB}/Images"))));
}

#[test]
fn excluded_folder_is_unlinked() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let mut s = d.settings().clone();
    s.exclusions.push(p(&format!("{HOME}/Downloads")));
    d.update_settings(s).unwrap();
    assert!(!d.fs().is_link(p(&format!("{LIB}/Code/stray.js"))));
}

#[test]
fn search_ranks_and_scopes() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let resumes = d.search("resume", None).unwrap();
    assert_eq!(resumes.len(), 2);
    let images = d.search("resume", Some(dewey_core::CategoryId(2))).unwrap();
    assert!(images.is_empty());
    // Short queries take the fuzzy path over the category.
    let fuzzy = d.search("ta", None).unwrap();
    assert!(fuzzy.iter().any(|e| e.name == "taxes-2023.pdf"));
}

#[test]
fn protocol_round_trip_over_handle() {
    let mut d = dewey(messy_home());
    let (resp, events) = d.handle(Request::ScanNow);
    assert!(matches!(resp, Response::Report(_)));
    assert!(events.iter().any(|e| matches!(e, Event::FileAdded(_))));

    let (resp, _) = d.handle(Request::ListCategory { category: dewey_core::CategoryId(5) });
    match resp {
        Response::Files(files) => assert!(files.iter().any(|f| f.name == "dewey")),
        other => panic!("unexpected {other:?}"),
    }

    let (resp, _) = d.handle(Request::GetSettings);
    assert!(matches!(resp, Response::Settings(_)));

    let mut bad = d.settings().clone();
    bad.library_root = p("relative/path");
    let (resp, _) = d.handle(Request::UpdateSettings(bad));
    assert!(matches!(resp, Response::Error(_)));
}

#[test]
fn library_root_cannot_change() {
    let mut d = dewey(messy_home());
    let mut s = d.settings().clone();
    s.library_root = p("/elsewhere/lib");
    assert!(d.update_settings(s).is_err());
}

#[test]
fn write_targets_stay_inside_library() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    for w in d.fs().writes() {
        let path = match &w {
            Write::Symlink { link, .. } => link,
            Write::RemoveLink(p) | Write::RemoveDir(p) | Write::CreateDir(p) => p,
        };
        assert!(path.starts_with(LIB), "{}", path.display());
    }
}
