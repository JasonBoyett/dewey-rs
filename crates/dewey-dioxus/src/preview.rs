//! Preview pane, context menu, and their shared Open and Reveal actions.
use crate::{
    app::{Menu, Selection},
    display::{format_date, format_size},
    library::blocking,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use dewey_core::{actions, FileEntry};
use dioxus_native::prelude::*;

const REVEAL: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else if cfg!(windows) {
    "Show in File Explorer"
} else {
    "Show in File Manager"
};

#[component]
pub fn PreviewPane(mut selected: Selection, status: Signal<Option<String>>) -> Element {
    rsx! {
        if let Some(entry) = selected() {
            aside { class: "preview w-80 shrink-0 overflow-auto border-l border-slate-200 bg-slate-50 p-5",
                div { class: "flex items-center justify-between mb-4",
                    h2 { class: "text-lg font-semibold", "Preview" }
                    button { class: "action", onclick: move |_| selected.set(None), "Close" }
                }
                FilePreview { key: "{entry.original_path.display()}:{entry.modified}", entry, status }
            }
        }
    }
}

#[component]
pub fn ContextMenu(
    mut menu: Menu,
    mut selected: Selection,
    status: Signal<Option<String>>,
) -> Element {
    rsx! {
        if let Some((entry, x, y)) = menu() {
            div { class: "absolute inset-0",
                onclick: move |_| menu.set(None),
                oncontextmenu: move |e| { e.prevent_default(); menu.set(None); },
                div { class: "absolute flex flex-col rounded-lg border border-slate-300 bg-white p-1 shadow-lg",
                    style: "width: 210px; left: min({x}px, 100vw - 216px); top: min({y}px, 100vh - 130px)",
                    button { class: "menu-item", onclick: { let file = entry.clone(); move |_| selected.set(Some(file.clone())) }, "Preview" }
                    FileActions { entry: entry.clone(), status, in_menu: true }
                }
            }
        }
    }
}

#[component]
fn FileActions(entry: FileEntry, status: Signal<Option<String>>, in_menu: bool) -> Element {
    let class = if in_menu { "menu-item" } else { "action" };
    let file = entry.clone();
    rsx! {
        button { class, onclick: move |_| report(status, &file.name, actions::open(&file.original_path), "open"), "Open" }
        button { class, onclick: move |_| report(status, &entry.name, actions::reveal(&entry.original_path), "reveal"), "{REVEAL}" }
    }
}

#[component]
fn FilePreview(entry: FileEntry, status: Signal<Option<String>>) -> Element {
    use actions::Preview;
    let preview = use_resource(use_reactive((&entry,), |(file,)| {
        blocking(move || actions::preview(&file))
    }));
    let content = match &*preview.read() {
        None => rsx! { "Loading preview…" },
        Some(Preview::Message(message)) => rsx! { "{message}" },
        Some(Preview::Text(text)) => {
            rsx! { pre { class: "whitespace-pre-wrap break-all text-xs", "{text}" } }
        }
        Some(Preview::Image(kind, bytes)) => {
            let src = format!("data:image/{kind};base64,{}", STANDARD.encode(bytes));
            rsx! { img { class: "w-full object-contain", src, alt: "{entry.name}" } }
        }
    };
    rsx! {
        div { class: "rounded-lg border border-slate-200 bg-white p-3 overflow-auto max-h-96", {content} }
        h3 { class: "mt-4 font-semibold break-all", "{entry.name}" }
        p { class: "my-2 text-xs text-slate-600 break-all", "{entry.original_path.display()}" }
        p { class: "text-xs text-slate-600", "{format_size(entry.size)} · {format_date(entry.modified)}" }
        div { class: "flex flex-wrap gap-2 mt-4",
            FileActions { entry, status, in_menu: false }
        }
    }
}

/// Shows a failed Open or Reveal in the window; clears the message on success.
pub fn report(
    mut status: Signal<Option<String>>,
    name: &str,
    result: std::io::Result<()>,
    verb: &str,
) {
    match result {
        Ok(()) => status.set(None),
        Err(e) => status.set(Some(format!("Could not {verb} {name}: {e}"))),
    }
}
