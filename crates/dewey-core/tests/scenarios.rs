//! End-to-end scenarios against the in-memory file system. The library is a map in the index,
//! so these tests assert on index rows: library path -> original path.

use std::path::{Path, PathBuf};

use dewey_core::mock_fs::MockFs;
use dewey_core::{CategoryId, Dewey, Event, Index, LayoutStrategy, Request, Response, Settings};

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

/// The original a library path maps to, if the map has that path.
fn mapped(d: &Dewey<MockFs>, library_path: &str) -> Option<PathBuf> {
    d.index()
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.link_path == p(library_path))
        .map(|e| e.original_path)
}

fn library_paths(d: &Dewey<MockFs>) -> Vec<String> {
    d.index()
        .entries()
        .unwrap()
        .into_iter()
        .map(|e| e.link_path.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn messy_home_is_mapped_by_category() {
    let mut d = dewey(messy_home());
    let (report, events) = d.scan().unwrap();
    assert!(report.errors.iter().any(|e| e.contains("Vault")), "denied folder reported");
    assert!(matches!(events.last(), Some(Event::ScanFinished)));

    // Name clash: both resumes are prefixed with their source folder, then bucketed by letter.
    assert_eq!(
        mapped(&d, &format!("{LIB}/Documents/D/Downloads - resume.pdf")),
        Some(p(&format!("{HOME}/Downloads/resume.pdf")))
    );
    assert_eq!(
        mapped(&d, &format!("{LIB}/Documents/W/Work - resume.pdf")),
        Some(p(&format!("{HOME}/Documents/Work/resume.pdf")))
    );
    // Images are grouped by creation year.
    assert_eq!(
        mapped(&d, &format!("{LIB}/Images/2024/IMG_2041.HEIC")),
        Some(p(&format!("{HOME}/Desktop/IMG_2041.HEIC")))
    );
    // The project is one entry, and its inner files are not entries of their own.
    assert_eq!(
        mapped(&d, &format!("{LIB}/Code/dewey")),
        Some(p(&format!("{HOME}/projects/dewey")))
    );
    assert!(library_paths(&d).iter().all(|l| !l.ends_with("main.rs")));
    // A lone loose source file is a stray, mapped into Code on its own.
    assert_eq!(
        mapped(&d, &format!("{LIB}/Code/stray.js")),
        Some(p(&format!("{HOME}/Downloads/stray.js")))
    );
}

#[test]
fn a_scan_writes_nothing_to_disk() {
    // The mock panics on any write outside the library, and the map needs no writes at all.
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    assert!(d.fs().writes().is_empty(), "the map is in the index, not on disk");
    assert!(d.fs().all_links().is_empty());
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
fn rescan_of_unchanged_files_emits_no_changes() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let (report, events) = d.scan().unwrap();
    assert_eq!((report.created, report.removed), (0, 0));
    assert!(!events.iter().any(|e| matches!(e, Event::FileAdded(_) | Event::FileRemoved(_))));
}

#[test]
fn deleted_file_leaves_the_map() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let path = format!("{LIB}/Code/stray.js");
    assert!(mapped(&d, &path).is_some());
    d.fs().delete(format!("{HOME}/Downloads/stray.js"));
    let (_, events) = d.scan().unwrap();
    assert!(mapped(&d, &path).is_none());
    assert!(events.iter().any(|e| matches!(e, Event::FileRemoved(_))));
}

#[test]
fn moved_file_within_watched_folders_keeps_its_place() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let place = format!("{LIB}/Images/2024/IMG_2041.HEIC");
    d.fs().move_to(format!("{HOME}/Desktop/IMG_2041.HEIC"), format!("{HOME}/Documents/IMG_2041.HEIC"));
    let (_, events) = d.scan().unwrap();
    // Same name and creation year, so the place stays put and only the original moved.
    assert_eq!(mapped(&d, &place), Some(p(&format!("{HOME}/Documents/IMG_2041.HEIC"))));
    assert!(events.iter().any(|e| matches!(e, Event::FileMoved { .. })));
}

#[test]
fn renamed_file_is_mapped_under_its_new_name() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    d.fs().move_to(format!("{HOME}/Downloads/resume.pdf"), format!("{HOME}/Downloads/CV.pdf"));
    d.scan().unwrap();
    assert!(mapped(&d, &format!("{LIB}/Documents/D/Downloads - resume.pdf")).is_none());
    // With the clash gone, both files get plain names.
    assert_eq!(
        mapped(&d, &format!("{LIB}/Documents/C/CV.pdf")),
        Some(p(&format!("{HOME}/Downloads/CV.pdf")))
    );
}

#[test]
fn unreadable_folder_keeps_its_existing_entries() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let place = format!("{LIB}/Documents/W/Work - resume.pdf");
    assert!(mapped(&d, &place).is_some());
    d.fs().deny(format!("{HOME}/Documents/Work"));
    d.scan().unwrap();
    assert!(mapped(&d, &place).is_some(), "a permission error must not drop entries");
}

#[test]
fn changing_a_layout_remaps_straight_away() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let mut s = d.settings().clone();
    let docs = s.categories.iter_mut().find(|c| c.name == "Documents").unwrap();
    docs.settings.layout = LayoutStrategy::Flat;
    d.update_settings(s).unwrap();
    assert!(mapped(&d, &format!("{LIB}/Documents/D/Downloads - resume.pdf")).is_none());
    assert!(mapped(&d, &format!("{LIB}/Documents/Downloads - resume.pdf")).is_some());
}

#[test]
fn disabling_a_category_removes_its_entries() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let mut s = d.settings().clone();
    s.categories.iter_mut().find(|c| c.name == "Images").unwrap().settings.enabled = false;
    d.update_settings(s).unwrap();
    assert!(library_paths(&d).iter().all(|l| !l.starts_with(&format!("{LIB}/Images"))));
}

#[test]
fn excluded_folder_leaves_the_map() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let mut s = d.settings().clone();
    s.exclusions.push(p(&format!("{HOME}/Downloads")));
    d.update_settings(s).unwrap();
    assert!(mapped(&d, &format!("{LIB}/Code/stray.js")).is_none());
}

#[test]
fn package_folders_are_skipped_or_mapped_as_units() {
    let fs = MockFs::builder()
        .home(HOME)
        .library_root(LIB)
        .dir("Pictures/Photos Library.photoslibrary")
        .file("Pictures/Photos Library.photoslibrary/database/cache/44cf5ca2.txt")
        .file("Pictures/Photos Library.photoslibrary/originals/IMG_1.jpg")
        .dir("Docs/Report.pages")
        .file("Docs/Report.pages/Index.xml")
        .file("Docs/notes.txt")
        .build();
    let mut d = dewey(fs);
    d.scan().unwrap();
    let all = library_paths(&d);
    // The Photos library is skipped entirely, so nothing from inside it is mapped.
    assert!(all.iter().all(|l| !l.contains("cache") && !l.contains("IMG_1")));
    // The Pages document is one entry, not its XML internals.
    assert_eq!(
        mapped(&d, &format!("{LIB}/Documents/R/Report.pages")),
        Some(p(&format!("{HOME}/Docs/Report.pages")))
    );
    assert!(all.iter().all(|l| !l.contains("Index.xml")));
    assert!(mapped(&d, &format!("{LIB}/Documents/N/notes.txt")).is_some());
}

#[test]
fn search_ranks_and_scopes() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    assert_eq!(d.search("resume", None).unwrap().len(), 2);
    assert!(d.search("resume", Some(CategoryId(2))).unwrap().is_empty());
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

    let (resp, _) = d.handle(Request::ListCategory { category: Some(CategoryId(5)), offset: 0, limit: 50 });
    match resp {
        Response::Page(page) => {
            assert_eq!(page.total, 2);
            assert!(page.files.iter().any(|f| f.name == "dewey"));
        }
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
fn changing_the_library_root_remaps_the_view() {
    let mut d = dewey(messy_home());
    d.scan().unwrap();
    let mut s = d.settings().clone();
    s.library_root = p("/elsewhere/lib");
    d.update_settings(s).unwrap();
    assert!(mapped(&d, "/elsewhere/lib/Code/stray.js").is_some());
    assert!(mapped(&d, &format!("{LIB}/Code/stray.js")).is_none());
}
