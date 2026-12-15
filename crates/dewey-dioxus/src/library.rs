//! Daemon connection, live updates, and paged library queries.
use dewey_core::{Category, CategoryId, DaemonClient, Event, FileEntry, Library, Locations};
use dioxus_native::prelude::*;
use std::sync::OnceLock;
use std::time::Duration;

/// One client for the whole app. It is cheap to clone and every call opens its own connection.
fn client() -> DaemonClient {
    static CLIENT: OnceLock<DaemonClient> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            let loc = Locations::resolve().expect("cannot find the home directory");
            DaemonClient::new(loc.socket)
        })
        .clone()
}

/// Runs a blocking call on a worker thread and waits for it without needing a runtime.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.expect("worker thread panicked")
}

pub type Categories = Resource<dewey_core::Result<Vec<Category>>>;
pub type FileTypes = Resource<(Option<CategoryId>, dewey_core::Result<Vec<String>>)>;

/// A slice of the filtered library. `rows[i]` represents file `start + i`.
#[derive(Default)]
pub struct Window {
    pub total: usize,
    pub start: usize,
    pub rows: Vec<FileEntry>,
    pub loaded: bool,
    pub error: Option<String>,
}

fn use_updates(mut categories: Categories) -> Signal<u64> {
    // Bumped whenever the daemon reports a change, so the visible rows reload.
    let mut revision = use_signal(|| 0u64);
    // Live updates: subscribe, bump the revision on relevant events, and resubscribe if the
    // daemon goes away.
    use_future(move || async move {
        let mut reconnecting = false;
        loop {
            let subscribed = blocking(|| client().subscribe()).await;
            let Ok(mut rx) = subscribed else {
                reconnecting = true;
                blocking(|| std::thread::sleep(Duration::from_secs(2))).await;
                continue;
            };
            // The daemon may still be scanning when the window first opens.
            if reconnecting {
                categories.restart();
                revision.set(revision() + 1);
            }
            reconnecting = true;
            loop {
                let (back, ev) = blocking(move || {
                    let ev = rx.recv();
                    (rx, ev)
                })
                .await;
                rx = back;
                match ev {
                    // The daemon sends each batch's changes, then ScanFinished. Reloading once
                    // per batch keeps the window quiet during a burst.
                    Ok(Event::ScanFinished) => revision.set(revision() + 1),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            blocking(|| std::thread::sleep(Duration::from_secs(2))).await;
        }
    });
    revision
}

pub fn use_library(
    category: Signal<Option<CategoryId>>,
    query: Signal<String>,
    filters: Signal<Vec<String>>,
    page: Memo<(usize, usize)>,
) -> (Categories, FileTypes, Signal<Window>) {
    let mut cache = use_signal(Window::default);
    let categories = use_resource(|| async { blocking(|| client().categories()).await });
    let revision = use_updates(categories);
    let types = use_resource(move || async move {
        let cat = category();
        let _ = revision();
        (cat, blocking(move || client().file_types(cat)).await)
    });

    // Apply type filters before paging and ranking, not just to the visible window.
    let _page = use_resource(move || async move {
        let cat = category();
        let q = query();
        let _ = revision();
        let kinds = filters();
        let (start, limit) = page();
        let fetched =
            blocking(move || client().filtered_page(cat, &kinds, &q, start as u64, limit as u64))
                .await;
        match fetched {
            Ok(page) => cache.set(Window {
                total: page.total as usize,
                start,
                rows: page.files,
                loaded: true,
                error: None,
            }),
            Err(e) => cache.write().error = Some(format!("Cannot load files: {e}")),
        }
    });
    (categories, types, cache)
}
