//! List/grid viewport. Only the visible files and a small overscan are mounted.
use crate::{
    app::{Menu, Selection},
    file_row::FileRow,
    library::Window,
    view::Layout,
};
use dewey_core::ViewMode;
use dioxus_native::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub struct Viewport {
    pub first: Signal<usize>,
    pub page: Memo<(usize, usize)>,
    size: Signal<(usize, usize)>,
    layout: Memo<Layout>,
}

pub fn use_viewport(mode: Signal<ViewMode>, zoom: Signal<i32>) -> Viewport {
    let size = use_signal(|| (840usize, 480usize));
    let first = use_signal(|| 0usize);
    let layout = use_memo(move || Layout::new(mode(), zoom(), size().0));
    let page = use_memo(move || layout().page(first(), size().1));
    Viewport {
        first,
        page,
        size,
        layout,
    }
}

#[component]
pub fn FileBrowser(
    view: Viewport,
    cache: Signal<Window>,
    scroll_key: String,
    selected: Selection,
    menu: Menu,
    status: Signal<Option<String>>,
) -> Element {
    let Viewport {
        mut first,
        size: mut viewport,
        layout,
        ..
    } = view;
    let mut scroller = use_signal(|| None::<std::rc::Rc<MountedData>>);
    // Keep the first visible file in view when changing scale or reflowing the grid.
    use_effect(move || {
        let geometry = layout();
        let anchor = *first.peek();
        if anchor == 0 {
            return;
        }
        if let Some(node) = scroller.peek().clone() {
            let y = geometry.offset(anchor);
            spawn(async move {
                let _ = node
                    .scroll((0.0, y as f64).into(), ScrollBehavior::Instant)
                    .await;
            });
        }
    });

    // Only the rows near the viewport are rendered. Spacers stand in for the rest so the
    // scrollbar reflects the whole library.
    let window = cache.read();
    let geometry = layout();
    let cols = geometry.columns;
    let first_file = first() / cols * cols;
    let visible_end = first_file + geometry.visible(viewport().1);
    let total = window.total;
    let range = geometry.range(first_file, viewport().1);
    let lo = range
        .start
        .max(window.start.next_multiple_of(cols))
        .min(total);
    let hi = range
        .end
        .min(window.start + window.rows.len())
        .min(total)
        .max(lo);
    let top_pad = geometry.offset(lo);
    let bottom_pad = (total.div_ceil(cols) - hi.div_ceil(cols)) * geometry.height;
    let visible_rows = (lo..hi).map(|idx| (idx, window.rows[idx - window.start].clone()));
    rsx! {
        if !geometry.grid {
            div { class: "flex items-center gap-3 bg-slate-100 rounded-lg text-xs font-semibold text-slate-600 py-2 px-3",
                span { class: "flex-1", "Name" }
                span { class: "size-column", "Size" }
                span { class: "date-column", "Modified" }
                span { class: "w-14" }
            }
        }
        if window.loaded && total == 0 { p { class: "p-4 text-slate-600", "No files found in this view." } }
        // Clip hit testing separately: Blitz can target scrolled-out rows over the toolbar.
        div { class: "flex-1 min-h-0 overflow-hidden",
            {rsx! { div {
                key: "{scroll_key}",
                class: "h-full overflow-y-auto overflow-x-hidden",
                onmounted: move |e| scroller.set(Some(e.data())),
                onresize: move |e| {
                    if let Ok(size) = e.get_content_box_size() {
                        let next = (size.width as usize, size.height as usize);
                        if viewport() != next { viewport.set(next); }
                    }
                },
                onscroll: move |e| {
                    let next = e.scroll_top().max(0.0) as usize / geometry.height * cols;
                    if first() != next { first.set(next); }
                },
                div { style: "height: {top_pad}px" }
                div { style: "display: grid; grid-template-columns: repeat({cols}, minmax(0, 1fr))",
                    for (idx, entry) in visible_rows {
                        FileRow { key: "{idx}", entry, status, selected, menu, geometry,
                            visible: idx >= first_file && idx < visible_end }
                    }
                }
                div { style: "height: {bottom_pad}px" }
            } }}
        }
    }
}
