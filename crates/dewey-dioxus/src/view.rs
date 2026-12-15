/// Rows rendered above and below the viewport, so a fast scroll does not show gaps.
const OVERSCAN: usize = 20;
/// Rows fetched from the daemon per request. The window is re-fetched only when the scroll
/// position crosses into a different chunk, not on every pixel.
const CHUNK: usize = 200;

use dewey_core::ViewMode;
use dioxus_native::prelude::*;
use std::ops::Range;
use std::rc::Rc;

/// Both the grid and the virtual scroll spacers must use the same row boundaries.
#[derive(Clone, Copy, PartialEq)]
pub struct Layout {
    pub grid: bool,
    pub columns: usize,
    pub height: usize,
    pub size: usize,
}

impl Layout {
    pub fn new(mode: ViewMode, zoom: i32, width: usize) -> Self {
        let grid = mode == ViewMode::Grid;
        let size = (if grid { 128 } else { 44 }) * zoom as usize / 100;
        let columns = if grid {
            (width / (size + 32)).max(1)
        } else {
            1
        };
        let height = size + if grid { 76 } else { 18 };
        Self {
            grid,
            columns,
            height,
            size,
        }
    }

    pub fn offset(self, index: usize) -> usize {
        index / self.columns * self.height
    }

    pub fn visible(self, height: usize) -> usize {
        (height.div_ceil(self.height) + 1) * self.columns
    }

    pub fn range(self, index: usize, height: usize) -> Range<usize> {
        let first = index / self.columns * self.columns;
        let extra = OVERSCAN.next_multiple_of(self.columns);
        first.saturating_sub(extra)..first + self.visible(height) + extra
    }

    pub fn page(self, index: usize, height: usize) -> (usize, usize) {
        let range = self.range(index, height);
        let start = range.start / CHUNK * CHUNK;
        let limit = (range.end - start).div_ceil(CHUNK).max(2) * CHUNK;
        (start, limit)
    }
}

#[test]
fn reflow_keeps_anchor_and_complete_rows_across_pages() {
    for width in [320, 840, 1240, 3840] {
        for zoom in [MIN, 100, MAX] {
            let grid = Layout::new(ViewMode::Grid, zoom, width);
            for anchor in [0, 199, 200, 401, 2003] {
                let top = grid.offset(anchor);
                let window = grid.range(anchor, 1800);
                let (start, count) = grid.page(anchor, 1800);
                assert!(start <= window.start && start + count >= window.end);
                assert_eq!(window.start % grid.columns, 0);
                assert_eq!(window.end % grid.columns, 0);
                assert!(window.contains(&anchor));
                assert!(grid.offset(window.end) >= top + 1800);
                assert_eq!(grid.offset(anchor / grid.columns * grid.columns), top);
            }
        }
    }
}

#[component]
pub fn ViewTabs(mut mode: Signal<ViewMode>) -> Element {
    rsx! {
        div { class: "flex gap-1 rounded-lg bg-slate-100 p-1", role: "group", aria_label: "File view",
            for (choice, label, glyph) in [(ViewMode::List, "List", "list"), (ViewMode::Grid, "Grid", "library")] {
                button {
                    class: "flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-semibold",
                    class: if mode() == choice { "bg-white text-teal-800 shadow-sm" } else { "text-slate-600 hover:bg-slate-200" },
                    aria_pressed: mode() == choice,
                    onclick: move |_| mode.set(choice),
                    {crate::display::icon(glyph)}
                    "{label}"
                }
            }
        }
    }
}

const MIN: i32 = 75;
const MAX: i32 = 225;
const TRACK: f64 = 144.0;

#[component]
pub fn Zoom(mut zoom: Signal<i32>) -> Element {
    let mut slider = use_signal(|| None::<Rc<MountedData>>);
    let mut dragging = use_signal(|| None::<i32>);
    let pos = TRACK * (zoom() - MIN) as f64 / (MAX - MIN) as f64;
    let mut change = move |n: i32| {
        let next = n.clamp(MIN, MAX);
        if zoom() != next {
            zoom.set(next);
        }
    };
    let mut point = move |x: f64| {
        let steps = ((x - 8.0) / TRACK * ((MAX - MIN) / 5) as f64).round() as i32;
        change(MIN + steps * 5);
    };
    rsx! {
        footer { class: "flex shrink-0 justify-end items-center gap-1 border-t border-slate-200 py-2 text-slate-600",
            button { class: "zoom-step", aria_label: "Zoom out", onclick: move |_| change(zoom() - 10), "−" }
            div {
                role: "slider", tabindex: "0", aria_label: "Preview size",
                aria_valuemin: MIN, aria_valuemax: MAX, aria_valuenow: zoom(), aria_valuetext: "{zoom}%",
                class: "relative h-7 shrink-0 cursor-pointer select-none rounded focus-visible:outline-teal-700",
                style: "width: 160px; touch-action: none",
                onmounted: move |e| slider.set(Some(e.data())),
                onpointerdown: move |e| {
                    let id = e.pointer_id();
                    dragging.set(Some(id));
                    point(e.element_coordinates().x);
                    if let Some(node) = slider() {
                        spawn(async move { let _ = node.set_pointer_capture(id).await; });
                    }
                },
                onpointermove: move |e| if dragging() == Some(e.pointer_id()) { point(e.element_coordinates().x); },
                onpointerup: move |_| dragging.set(None),
                onpointercancel: move |_| dragging.set(None),
                onkeydown: move |e| {
                    let next = match e.code() {
                        Code::ArrowRight | Code::ArrowUp => zoom() + 5,
                        Code::ArrowLeft | Code::ArrowDown => zoom() - 5,
                        Code::Home => MIN,
                        Code::End => MAX,
                        _ => return,
                    };
                    e.prevent_default();
                    change(next);
                },
                div { class: "pointer-events-none absolute left-2 right-2 top-3 h-1 bg-slate-200 rounded-full" }
                div { class: "pointer-events-none absolute left-2 top-3 h-1 bg-teal-700 rounded-full", style: "width: {pos}px" }
                div { class: "pointer-events-none absolute top-1.5 h-4 w-4 bg-white border-2 border-teal-700 rounded-full shadow-sm", style: "left: {pos}px" }
            }
            button { class: "zoom-step", aria_label: "Zoom in", onclick: move |_| change(zoom() + 10), "+" }
            button { class: "w-12 text-xs font-medium tabular-nums hover:text-teal-700", title: "Reset zoom", onclick: move |_| zoom.set(100), "{zoom}%" }
        }
    }
}
