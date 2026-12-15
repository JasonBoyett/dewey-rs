//! dewey-dioxus: the Dioxus Native UI. Talks to the daemon through the shared `Library` trait
//! and nothing else. The UI never reads the disk or the index itself.

use std::sync::OnceLock;
use std::time::Duration;

use dewey_core::time::civil_from_days;
use dewey_core::{actions, CategoryId, DaemonClient, Event, FileEntry, Library, Locations};
use dioxus_native::prelude::*;
use dioxus_native::winit::dpi::LogicalSize;
use dioxus_native::{Config, WindowAttributes};

/// Rows rendered at once. Rendering every row of a large library freezes the window.
const PAGE: usize = 200;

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
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.expect("worker thread panicked")
}

fn main() {
    let window = WindowAttributes::default()
        .with_title("Dewey")
        .with_surface_size(LogicalSize::new(1100.0, 720.0));
    let config = Config::new().with_window_attributes(window);
    dioxus_native::launch_cfg(app, vec![], vec![Box::new(config) as Box<dyn std::any::Any>]);
}

fn app() -> Element {
    // None means the All view.
    let mut category: Signal<Option<CategoryId>> = use_signal(|| Some(CategoryId(1)));
    let mut query = use_signal(String::new);
    // Bumped whenever the daemon reports a change, so the file list reloads.
    let mut revision = use_signal(|| 0u64);
    // How many rows of the current list are rendered.
    let mut shown = use_signal(|| PAGE);
    // The last Open or Reveal failure, shown until the next action succeeds.
    let status: Signal<Option<String>> = use_signal(|| None);

    let categories = use_resource(|| async { blocking(|| client().categories()).await });

    // Live updates: subscribe, bump the revision on relevant events, and resubscribe if the
    // daemon goes away.
    use_future(move || async move {
        loop {
            let subscribed = blocking(|| client().subscribe()).await;
            let Ok(mut rx) = subscribed else {
                blocking(|| std::thread::sleep(Duration::from_secs(2))).await;
                continue;
            };
            loop {
                let (back, ev) = blocking(move || {
                    let ev = rx.recv();
                    (rx, ev)
                })
                .await;
                rx = back;
                match ev {
                    Ok(Event::FileAdded(_) | Event::FileRemoved(_) | Event::FileMoved { .. } | Event::ScanFinished) => {
                        revision.set(revision() + 1);
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            blocking(|| std::thread::sleep(Duration::from_secs(2))).await;
        }
    });

    let files = use_resource(move || async move {
        let cat = category();
        let q = query();
        let _ = revision(); // reload when the library changes
        blocking(move || {
            if q.trim().is_empty() {
                match cat {
                    Some(c) => client().list_category(c),
                    None => client().search("", None),
                }
            } else {
                client().search(&q, cat)
            }
        })
        .await
    });

    let sidebar = match &*categories.read_unchecked() {
        Some(Ok(cats)) => {
            let cats = cats.clone();
            rsx! {
                button {
                    style: nav_style(category() .is_none()),
                    onclick: move |_| { category.set(None); shown.set(PAGE); },
                    "All"
                }
                for cat in cats {
                    button {
                        style: nav_style(category() == Some(cat.id)),
                        onclick: move |_| { category.set(Some(cat.id)); shown.set(PAGE); },
                        "{cat.name}"
                    }
                }
            }
        }
        Some(Err(e)) => rsx! { p { style: "color: #b00020", "Cannot reach the daemon: {e}" } },
        None => rsx! { p { "Connecting..." } },
    };

    let body = match &*files.read_unchecked() {
        Some(Ok(list)) => {
            let total = list.len();
            let count = shown().min(total);
            let page: Vec<FileEntry> = list.iter().take(count).cloned().collect();
            let remaining = total - count;
            let more = format!("Show {} more ({remaining} left)", PAGE.min(remaining));
            rsx! {
                p { style: "color: #666", "{total} items" }
                for entry in page {
                    FileRow { entry, status }
                }
                if remaining > 0 {
                    button {
                        style: "padding: 8px; margin: 8px 0",
                        onclick: move |_| shown.set(shown() + PAGE),
                        "{more}"
                    }
                }
            }
        }
        Some(Err(e)) => rsx! { p { style: "color: #b00020", "Error: {e}" } },
        None => rsx! { p { "Loading..." } },
    };

    rsx! {
        div { style: "display: flex; width: 100%; height: 100%; box-sizing: border-box; overflow: hidden; font-family: system-ui, sans-serif; color: #222",
            nav { style: "width: 180px; padding: 12px; background: #f4f4f6; display: flex; flex-direction: column; gap: 4px",
                h3 { style: "margin: 4px 0 12px", "Dewey" }
                {sidebar}
            }
            main { style: "flex: 1 1 0; min-width: 0; padding: 16px; display: flex; flex-direction: column; gap: 8px; box-sizing: border-box",
                if let Some(msg) = status() {
                    p { style: "color: #b00020; margin: 0", "{msg}" }
                }
                input {
                    style: "width: 100%; box-sizing: border-box; padding: 8px; font-size: 14px",
                    placeholder: "Search file names",
                    value: "{query}",
                    oninput: move |e| { query.set(e.value()); shown.set(PAGE); },
                }
                div { style: "overflow: auto; display: flex; flex-direction: column",
                    {body}
                }
            }
        }
    }
}

#[component]
fn FileRow(entry: FileEntry, status: Signal<Option<String>>) -> Element {
    let open_name = entry.name.clone();
    let reveal_name = entry.name.clone();
    // The library is a map now, so both actions go straight to the original file.
    let open_path = entry.original_path.clone();
    let reveal_path = entry.original_path.clone();
    let source = entry
        .original_path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let badge = if entry.is_cloud_only {
        " · cloud"
    } else if matches!(entry.kind, dewey_core::EntryKind::Project(_)) {
        " · project"
    } else {
        ""
    };
    rsx! {
        div { style: "display: flex; align-items: center; gap: 12px; padding: 6px 4px; border-bottom: 1px solid #eee; min-width: 0",
            div { style: "flex: 1 1 0; min-width: 0; overflow: hidden",
                div { style: "font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis", "{entry.name}" }
                div { style: "font-size: 12px; color: #777", "{source} · {format_size(entry.size)} · {format_date(entry.modified)}{badge}" }
            }
            button {
                onclick: move |_| report(status, &open_name, actions::open(&open_path), "open"),
                "Open"
            }
            button {
                onclick: move |_| report(status, &reveal_name, actions::reveal(&reveal_path), "reveal"),
                "Reveal"
            }
        }
    }
}

/// Shows a failed Open or Reveal in the window; clears the message on success.
fn report(mut status: Signal<Option<String>>, name: &str, result: std::io::Result<()>, verb: &str) {
    match result {
        Ok(()) => status.set(None),
        Err(e) => status.set(Some(format!("Could not {verb} {name}: {e}"))),
    }
}

fn nav_style(active: bool) -> &'static str {
    if active {
        "padding: 6px 10px; text-align: left; background: #2b5fd9; color: white; border: none; border-radius: 4px"
    } else {
        "padding: 6px 10px; text-align: left; background: transparent; color: #222; border: none; border-radius: 4px"
    }
}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

fn format_date(unix: i64) -> String {
    let (y, m, d) = civil_from_days(unix.div_euclid(86_400));
    format!("{y}-{m:02}-{d:02}")
}
