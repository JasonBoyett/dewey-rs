//! End to end: the real socket server, driven through the `Library` trait the UIs use.
//! The file system is in memory, so the test touches nothing on disk except the socket.

#![cfg(unix)]

use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dewey_core::mock_fs::MockFs;
use dewey_core::{CategoryId, DaemonClient, Dewey, Error, Event, Index, Library, Settings};
use dewey_daemon::daemon::Daemon;
use dewey_daemon::server;

struct Harness {
    client: DaemonClient,
    _dir: tempfile::TempDir,
}

fn start() -> Harness {
    let fs = MockFs::builder()
        .home("/home/mom")
        .library_root("/data/dewey")
        .file("Downloads/resume.pdf")
        .file("Documents/Work/resume.pdf")
        .build();
    start_with(fs)
}

fn start_with(fs: MockFs) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("daemon.sock");
    let index = Index::open_in_memory().unwrap();
    let defaults = Settings::defaults(Path::new("/home/mom"), Path::new("/data/dewey"));
    let daemon = Arc::new(Daemon::new(Dewey::open(fs, index, defaults).unwrap()));
    let listener = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        let _ = server::serve(listener, daemon, None);
    });
    Harness { client: DaemonClient::new(socket), _dir: dir }
}

#[test]
fn file_types_filter_before_pagination_and_search() {
    let h = start_with(MockFs::builder()
        .home("/home/mom")
        .library_root("/data/dewey")
        .file("Documents/budget.PDF")
        .file("Documents/budget.txt")
        .file("Documents/notes.pdf")
        .file("Documents/budget.png")
        .build());
    h.client.scan_now().unwrap();
    let docs = Some(CategoryId(1));
    assert_eq!(h.client.file_types(docs).unwrap(), ["PDF", "TXT"]);
    let pdf = [String::from("PDF")];
    let page = h.client.filtered_page(docs, &pdf, "", 1, 1).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.files[0].name, "notes.pdf");
    let both = [String::from("PDF"), String::from("TXT")];
    for query in ["bu", "budget"] {
        assert_eq!(h.client.filtered_page(None, &pdf, query, 0, 10).unwrap().total, 1);
        assert_eq!(h.client.filtered_page(None, &both, query, 0, 10).unwrap().total, 2);
        assert_eq!(h.client.filtered_page(None, &[], query, 0, 10).unwrap().total, 3);
    }
    assert_eq!(h.client.filtered_page(None, &[], "", 0, 10).unwrap().total, 4);
}

#[test]
fn scan_then_query_through_the_library_trait() {
    let h = start();
    let report = h.client.scan_now().unwrap();
    assert_eq!(report.linked, 2);
    assert!(report.errors.is_empty());

    let documents = h.client.list_category(CategoryId(1)).unwrap();
    assert_eq!(documents.len(), 2);

    let hits = h.client.search("resume", None).unwrap();
    assert_eq!(hits.len(), 2);
    assert!(h.client.search("resume", Some(CategoryId(2))).unwrap().is_empty());

    let cats = h.client.categories().unwrap();
    assert_eq!(cats.len(), 5);
}

#[test]
fn settings_round_trip_and_validation_errors_reach_the_client() {
    let h = start();
    let mut s = h.client.settings().unwrap();
    assert_eq!(s.library_root.to_str(), Some("/data/dewey"));

    s.scan_interval_secs = 3_600;
    let report = h.client.update_settings(s.clone()).unwrap();
    assert!(report.errors.is_empty());
    assert_eq!(h.client.settings().unwrap().scan_interval_secs, 3_600);

    s.library_root = "relative".into();
    match h.client.update_settings(s) {
        Err(Error::Daemon(msg)) => assert!(msg.contains("absolute"), "{msg}"),
        other => panic!("expected a daemon error, got {other:?}"),
    }
}

#[test]
fn subscribers_receive_events_from_scans_triggered_by_any_client() {
    let h = start();
    let events = h.client.subscribe().unwrap();

    // A different client triggers the scan; the subscriber still hears about it.
    let other = h.client.clone();
    std::thread::spawn(move || {
        other.scan_now().unwrap();
    });

    let mut added = 0;
    let mut finished = false;
    while let Ok(ev) = events.recv_timeout(Duration::from_secs(5)) {
        match ev {
            Event::FileAdded(_) => added += 1,
            Event::ScanFinished => {
                finished = true;
                break;
            }
            _ => {}
        }
    }
    assert_eq!(added, 2);
    assert!(finished);
}

#[test]
fn pages_and_health_checks_work_over_the_socket() {
    let h = start();
    h.client.scan_now().unwrap();

    let page = h.client.list_page(Some(CategoryId(1)), 0, 1).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.files.len(), 1);
    let everything = h.client.list_page(None, 0, 50).unwrap();
    assert_eq!(everything.total, 2);

    let report = h.client.health_check().unwrap();
    assert_eq!(report.checked, 2);
    assert_eq!(report.missing + report.replaced, 0);
}

#[test]
fn an_unreachable_daemon_is_a_clear_error() {
    let client = DaemonClient::new("/nonexistent/dewey/daemon.sock");
    match client.scan_now() {
        Err(Error::Daemon(msg)) => assert!(msg.contains("cannot reach the daemon"), "{msg}"),
        other => panic!("expected a daemon error, got {other:?}"),
    }
}
