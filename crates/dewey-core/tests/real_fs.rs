//! Integration test against the real disk, in a temporary directory.

#![cfg(unix)]

use std::fs;
use std::path::Path;

use dewey_core::{Dewey, Index, RealFs, Settings};

fn write(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[test]
fn real_scan_links_and_leaves_originals_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let lib = tmp.path().join("data").join(".dewey");
    fs::create_dir_all(&home).unwrap();

    write(&home.join("Downloads/resume.pdf"), "pdf one");
    write(&home.join("Work/resume.pdf"), "pdf two");
    write(&home.join("Photos/cat.jpg"), "jpg");
    write(&home.join("app/.git/HEAD"), "ref");
    write(&home.join("app/Cargo.toml"), "[package]");
    write(&home.join("app/src/main.rs"), "fn main() {}");
    write(&home.join("Downloads/stray.js"), "console.log(1)");
    write(&home.join(".hidden/secret.pdf"), "hidden");

    let index = Index::open(&tmp.path().join("state/index.sqlite")).unwrap();
    let defaults = Settings::defaults(&home, &lib);
    let mut d = Dewey::open(RealFs, index, defaults).unwrap();
    let (report, _) = d.scan().unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);

    // Links point at the originals.
    let docs = lib.join("Documents");
    let downloads_link = fs::read_link(docs.join("D/Downloads - resume.pdf")).unwrap();
    assert_eq!(downloads_link, home.join("Downloads/resume.pdf"));
    assert_eq!(fs::read_dir(lib.join("Images")).unwrap().count(), 1, "cat.jpg is linked under a year folder");
    assert_eq!(fs::read_link(lib.join("Code/app")).unwrap(), home.join("app"));
    assert_eq!(fs::read_link(lib.join("Code/stray.js")).unwrap(), home.join("Downloads/stray.js"));

    // The hidden folder was skipped: no link anywhere in the library points into it.
    for link in dewey_core::library::list_links(&RealFs, &lib) {
        assert!(!fs::read_link(&link).unwrap().starts_with(home.join(".hidden")));
    }

    // Originals are untouched and still regular files.
    assert_eq!(fs::read_to_string(home.join("Downloads/resume.pdf")).unwrap(), "pdf one");
    assert!(!fs::symlink_metadata(home.join("Downloads/resume.pdf")).unwrap().file_type().is_symlink());

    // A second scan changes nothing.
    let before = fs::read_link(docs.join("D/Downloads - resume.pdf")).unwrap();
    d.scan().unwrap();
    assert_eq!(fs::read_link(docs.join("D/Downloads - resume.pdf")).unwrap(), before);

    // Deleting the original removes its link, and the original's folder is untouched.
    fs::remove_file(home.join("Downloads/stray.js")).unwrap();
    d.scan().unwrap();
    assert!(fs::symlink_metadata(lib.join("Code/stray.js")).is_err());
    assert!(fs::symlink_metadata(home.join("app/src/main.rs")).is_ok());
}
