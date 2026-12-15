//! Shared labels and icons used by the file browser and preview pane.
use dewey_core::time::civil_from_days;
use dioxus_native::prelude::*;

pub fn icon(name: &str) -> Element {
    let path = match name {
        "list" => "M3 5h1 M8 5h13 M3 12h1 M8 12h13 M3 19h1 M8 19h13",
        "library" => "M3 4h7v7H3z M14 4h7v7h-7z M3 15h7v6H3z M14 15h7v6h-7z",
        "document" => "M5 2h9l5 5v15H5z M14 2v6h5 M9 12h6 M9 16h5",
        "image" => "M3 4h18v16H3z M3 16l5-5 4 4 3-3 6 6 M16 8h1",
        "music" => {
            "M9 17V5l11-2v12 M9 17a3 3 0 1 1-6 0 3 3 0 1 1 6 0 M20 15a3 3 0 1 1-6 0 3 3 0 1 1 6 0"
        }
        "video" => "M3 6h12v12H3z M15 10l6-4v12l-6-4",
        "code" => "M7 7l-5 5 5 5 M17 7l5 5-5 5 M14 4l-4 16",
        "search" => "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0 M15 15l6 6",
        _ => "M2 5h7l3 3h10v12H2z",
    };
    rsx! {
        svg { width: "18", height: "18", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round",
            path { d: "{path}" }
        }
    }
}

pub fn format_size(bytes: u64) -> String {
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

pub fn format_date(unix: i64) -> String {
    let (y, m, d) = civil_from_days(unix.div_euclid(86_400));
    format!("{y}-{m:02}-{d:02}")
}
