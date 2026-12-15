//! Application shell and state shared between the browser controls.
use crate::{
    files::{use_viewport, FileBrowser},
    library::{use_library, Window},
    preview::{ContextMenu, PreviewPane},
    sidebar::Sidebar,
    toolbar::{Toolbar, TypeFilters},
    view::Zoom,
};
use dewey_core::{CategoryId, FileEntry, ViewMode};
use dioxus_native::prelude::*;

const CSS: &str = include_str!("../assets/app.css");
pub type Selection = Signal<Option<FileEntry>>;
pub type Menu = Signal<Option<(FileEntry, f64, f64)>>;

pub fn app() -> Element {
    #[cfg(target_os = "macos")]
    use_hook(crate::set_dock_icon);

    // None means the All view.
    let mut category: Signal<Option<CategoryId>> = use_signal(|| Some(CategoryId(1)));
    let query = use_signal(String::new);
    let mut filters = use_signal(Vec::<String>::new);
    let mut expanded = use_signal(|| false);
    // The last Open or Reveal failure, shown until the next action succeeds.
    let status: Signal<Option<String>> = use_signal(|| None);
    let mut selected: Selection = use_signal(|| None);
    let mut menu: Menu = use_signal(|| None);

    let mode = use_signal(|| ViewMode::List);
    let zoom = use_signal(|| 100i32);
    let view = use_viewport(mode, zoom);
    let (categories, types, mut cache) = use_library(category, query, filters, view.page);

    // Every change in scope starts at the top and closes the old selection.
    let reset = use_callback(move |()| {
        selected.set(None);
        menu.set(None);
        let mut first = view.first;
        first.set(0);
        cache.set(Window::default());
    });
    let switch_category = move |cat| {
        category.set(cat);
        filters.set(Vec::new());
        expanded.set(false);
        reset.call(());
    };
    let scroll_key = format!("{:?}|{:?}|{}", category(), filters(), query());

    rsx! {
        // The root takes the window height explicitly. Percentages do not resolve against an
        // unsized parent here, which left the list only as tall as its content.
        style { "{CSS}" }
        div { class: "relative flex w-full h-screen overflow-hidden bg-white text-sm text-slate-900",
            onkeydown: move |e| if e.code() == Code::Escape {
                if menu.peek().is_some() { menu.set(None); } else { selected.set(None); }
            },
            Sidebar { categories, category, on_select: switch_category }
            main { class: "flex flex-col flex-1 min-w-0 px-6",
                Toolbar { categories, category, mode, cache, query, reset }
                TypeFilters { types, category, filters, expanded, reset }
                if let Some(msg) = status() {
                    p { style: "color: #b00020; margin: 0", "{msg}" }
                }
                FileBrowser { view, cache, scroll_key, selected, menu, status }
                Zoom { zoom }
            }
            PreviewPane { selected, status }
            ContextMenu { menu, selected, status }
        }
    }
}
