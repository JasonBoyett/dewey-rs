//! Integration test against the real disk, in a temporary directory.

#![cfg(unix)]

use std::fs;
use std::path::Path;

use dewey_core::{Dewey, Event, Index, RealFs, Settings};

fn write(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[test]
fn key_files_require_keynote_package_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let key = home.join("selfsigned.key");
    write(&key, "unrelated data");
    write(&home.join("Slides.key/Index/Document.iwa"), "slides");
    let deck = home.join("Talk.KEY");
    let mut archive = zip::ZipWriter::new(fs::File::create(&deck).unwrap());
    archive.start_file("Index/Document.iwa", zip::write::SimpleFileOptions::default()).unwrap();
    drop(archive.finish().unwrap());
    let settings = Settings::defaults(&home, &tmp.path().join("library"));
    let mut d = Dewey::open(RealFs, Index::open_in_memory().unwrap(), settings).unwrap();
    d.scan().unwrap();
    assert!(!d.index().is_indexed(&key).unwrap());
    assert!(d.index().is_indexed(&deck).unwrap());
    assert!(d.index().is_indexed(&home.join("Slides.key")).unwrap());
    write(&deck, "unrelated data");
    d.apply_paths(&[deck.clone(), key.clone()]).unwrap();
    assert!(!d.index().is_indexed(&deck).unwrap());
    assert!(d.preview(&key).is_err());
    assert_eq!(fs::read_to_string(key).unwrap(), "unrelated data");
}

#[test]
fn real_scan_maps_originals_and_touches_nothing() {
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

    // The map points each library path at its original.
    let entries = d.index().entries().unwrap();
    let find = |suffix: &str| {
        entries
            .iter()
            .find(|e| e.link_path.to_string_lossy().ends_with(suffix))
            .unwrap_or_else(|| panic!("no entry ending in {suffix}"))
            .original_path
            .clone()
    };
    assert_eq!(find("Documents/D/Downloads - resume.pdf"), home.join("Downloads/resume.pdf"));
    assert_eq!(find("Code/app"), home.join("app"));
    assert_eq!(find("Code/stray.js"), home.join("Downloads/stray.js"));
    assert_eq!(report.linked as usize, entries.len());

    // Hidden folders are skipped.
    assert!(entries.iter().all(|e| !e.original_path.starts_with(home.join(".hidden"))));

    // Nothing was written: the library folder was never created, and originals are unchanged.
    assert!(!lib.exists(), "the library is a map now, not a folder");
    assert_eq!(fs::read_to_string(home.join("Downloads/resume.pdf")).unwrap(), "pdf one");
    assert!(!fs::symlink_metadata(home.join("Downloads/resume.pdf")).unwrap().file_type().is_symlink());

    // A second scan changes nothing.
    let (again, events) = d.scan().unwrap();
    assert_eq!((again.created, again.removed), (0, 0));
    assert!(!events.iter().any(|e| matches!(e, Event::FileAdded(_) | Event::FileRemoved(_))));

    // Deleting the original removes it from the map and leaves everything else alone.
    fs::remove_file(home.join("Downloads/stray.js")).unwrap();
    d.scan().unwrap();
    assert!(d
        .index()
        .entries()
        .unwrap()
        .iter()
        .all(|e| !e.original_path.ends_with("stray.js")));
    assert!(fs::symlink_metadata(home.join("app/src/main.rs")).is_ok());
}

#[test]
fn preview_reads_mapped_text_and_refuses_everything_else() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let lib = tmp.path().join("data").join(".dewey");
    fs::create_dir_all(&home).unwrap();

    write(&home.join("notes/todo.txt"), "buy milk\n");
    write(&home.join("notes/big.txt"), &"x".repeat(20_000));
    write(&home.join("notes/blob.png"), "a\0b");
    write(&home.join("secret/outside.txt"), "not mapped");
    // Only the notes folder is mapped by the scan below.
    let mut settings = Settings::defaults(&home, &lib);
    settings.scan_roots = vec![home.join("notes")];

    let index = Index::open(&tmp.path().join("state/index.sqlite")).unwrap();
    let mut d = Dewey::open(RealFs, index, settings).unwrap();
    d.scan().unwrap();

    let small = d.preview(&home.join("notes/todo.txt")).unwrap();
    assert_eq!(small.text.as_deref(), Some("buy milk\n"));
    assert!(!small.truncated);

    let big = d.preview(&home.join("notes/big.txt")).unwrap();
    assert!(big.truncated);
    assert_eq!(big.text.unwrap().len(), 16 * 1024);

    let binary = d.preview(&home.join("notes/blob.png")).unwrap();
    assert_eq!(binary.text, None);

    assert!(d.preview(&home.join("secret/outside.txt")).is_err());
}
