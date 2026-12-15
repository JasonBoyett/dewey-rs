use crate::{
    display::icon,
    library::{Categories, FileTypes, Window},
    view::ViewTabs,
};
use dewey_core::{CategoryId, ViewMode};
use dioxus_native::prelude::*;

#[component]
pub fn Toolbar(
    categories: Categories,
    category: Signal<Option<CategoryId>>,
    mode: Signal<ViewMode>,
    cache: Signal<Window>,
    mut query: Signal<String>,
    reset: EventHandler,
) -> Element {
    let title = categories
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .and_then(|cats| cats.iter().find(|c| Some(c.id) == category()))
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "All files".into());
    let window = cache.read();
    let total = window.total;
    let count_line = if let Some(err) = &window.error {
        rsx! { p { style: "color: #b00020; margin: 0", "{err}" } }
    } else if !window.loaded {
        rsx! { p { style: "color: #666; margin: 0", "Loading..." } }
    } else {
        let label = if total == 1 { "item" } else { "items" };
        rsx! { span { class: "text-sm text-slate-500", "{total} {label}" } }
    };
    rsx! {
        div { class: "flex flex-wrap items-center justify-between gap-3 pt-6 pb-3",
            div { class: "min-w-0",
                div { class: "flex flex-wrap gap-3 items-center mb-1",
                    h1 { class: "text-2xl tracking-tight font-bold truncate", "{title}" }
                    ViewTabs { mode }
                }
                {count_line}
            }
            div { class: "flex items-center gap-2 bg-slate-50 rounded-xl border border-slate-200 px-3 w-72 max-w-full focus-within:border-teal-600",
                {icon("search")}
                input {
                    class: "min-w-0 flex-1 bg-transparent py-2.5 outline-none",
                    placeholder: "Search {title}",
                    value: "{query}",
                    oninput: move |e| { query.set(e.value()); reset.call(()); },
                }
                if !query().is_empty() {
                    button { class: "text-teal-700 text-xs font-semibold", onclick: move |_| { query.set(String::new()); reset.call(()); }, "Clear" }
                }
            }
        }
    }
}

#[component]
pub fn TypeFilters(
    types: FileTypes,
    category: Signal<Option<CategoryId>>,
    mut filters: Signal<Vec<String>>,
    mut expanded: Signal<bool>,
    reset: EventHandler,
) -> Element {
    let active = filters();
    let mut choices = match &*types.read() {
        Some((cat, Ok(list))) if *cat == category() => list.clone(),
        _ => Vec::new(),
    };
    // Keep selected pills accessible even if their last file disappears during a scan.
    for kind in &active {
        if !choices.contains(kind) {
            choices.push(kind.clone());
        }
    }
    const COMMON: usize = 6;
    let hidden = choices
        .iter()
        .skip(COMMON)
        .filter(|k| !active.contains(k))
        .count();
    let pills = choices.into_iter().enumerate().filter_map(|(i, kind)| {
        let checked = active.contains(&kind);
        (expanded() || i < COMMON || checked).then_some((kind, checked))
    });
    rsx! {
        div { class: "flex flex-wrap gap-2 mb-4 max-h-32 overflow-auto", role: "group", aria_label: "File types",
            button {
                class: pill_style(active.is_empty()), aria_pressed: active.is_empty(),
                onclick: move |_| {
                    expanded.set(false);
                    if !filters.peek().is_empty() { filters.set(Vec::new()); reset.call(()); }
                },
                if active.is_empty() { "✓ " }
                "All"
            }
            for (kind, checked) in pills {
                button {
                    key: "{kind}", class: pill_style(checked), aria_pressed: checked,
                    onclick: move |_| {
                        if checked { filters.write().retain(|k| k != &kind); }
                        else { filters.write().push(kind.clone()); }
                        reset.call(());
                    },
                    if checked { "✓ " }
                    "{kind}"
                }
            }
            if hidden > 0 || expanded() {
                button { class: "px-2 text-xs font-semibold text-teal-700", aria_expanded: expanded(),
                    onclick: move |_| expanded.toggle(),
                    if expanded() { "Show fewer" } else { "+{hidden} more" }
                }
            }
        }
    }
}

fn pill_style(active: bool) -> &'static str {
    if active {
        "type-pill bg-teal-700 border-teal-700 text-white hover:bg-teal-800"
    } else {
        "type-pill bg-white border-slate-300 text-slate-600 hover:bg-teal-50 hover:border-teal-600"
    }
}
