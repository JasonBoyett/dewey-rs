//! A single file in list or grid mode.
use crate::{
    app::{Menu, Selection},
    display::{format_date, format_size},
    preview::report,
    thumbnail::Thumbnail,
    view::Layout,
};
use dewey_core::{actions, FileEntry};
use dioxus_native::prelude::*;

#[component]
pub fn FileRow(
    entry: FileEntry,
    geometry: Layout,
    visible: bool,
    status: Signal<Option<String>>,
    mut selected: Selection,
    mut menu: Menu,
) -> Element {
    let size = geometry.size;
    let active = selected
        .read()
        .as_ref()
        .is_some_and(|f| f.original_path == entry.original_path);
    let context = entry.clone();
    let file = entry.clone();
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
    let preview = rsx! { Thumbnail { entry: entry.clone(), visible, size } };
    rsx! {
        div { class: if geometry.grid { "min-w-0 rounded-xl p-2" } else { "flex min-w-0 items-center gap-3 border-b border-slate-100 px-3" },
            class: if active { "bg-teal-50" } else { "hover:bg-slate-50" },
            style: "height: {geometry.height}px",
            oncontextmenu: move |e| {
                e.prevent_default();
                let p = e.client_coordinates();
                menu.set(Some((context.clone(), p.x, p.y)));
            },
            if geometry.grid {
                button { class: "flex w-full h-full flex-col items-center justify-center gap-1.5", title: "{entry.name}",
                    onclick: move |_| selected.set(Some(file.clone())),
                    ondoubleclick: move |_| report(status, &entry.name, actions::open(&entry.original_path), "open"),
                    span { class: "flex w-full justify-center items-center rounded-lg bg-slate-50 overflow-hidden", style: "height: {size}px",
                        {preview}
                    }
                    span { class: "w-full truncate font-medium text-center", "{entry.name}" }
                    span { class: "w-full truncate text-xs text-slate-500 text-center", "{source}{badge}" }
                }
            } else {
                button { class: "flex flex-1 min-w-0 h-full items-center gap-3 text-left",
                    onclick: move |_| selected.set(Some(file.clone())),
                    {preview}
                    span { class: "flex-1 min-w-0",
                        span { class: "block font-medium truncate", "{entry.name}" }
                        span { class: "block mt-0.5 text-xs text-slate-500 truncate", "{source}{badge}" }
                    }
                    span { class: "size-column text-slate-600", "{format_size(entry.size)}" }
                    span { class: "date-column text-slate-600", "{format_date(entry.modified)}" }
                }
                button { class: "w-14 rounded-md py-1.5 text-teal-700 font-semibold text-xs hover:bg-teal-100", onclick: move |_| report(status, &entry.name, actions::open(&entry.original_path), "open"), "Open" }
            }
        }
    }
}
