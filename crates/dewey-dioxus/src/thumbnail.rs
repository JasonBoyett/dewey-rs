//! Thumbnail loading, caching, and the file-type fallback badge.
use base64::{engine::general_purpose::STANDARD, Engine};
use dewey_core::{actions, FileEntry};
use dioxus_native::prelude::*;
use std::sync::OnceLock;

const SMALL_RESOLUTION: u32 = 96;
const MEDIUM_RESOLUTION: u32 = 256;
const LARGE_RESOLUTION: u32 = 512;

// Request two image pixels per display pixel, capped at the largest cache tier.
const PIXELS_PER_DISPLAY_PIXEL: usize = 2;
const SMALL_MAX_SIZE: usize = SMALL_RESOLUTION as usize / PIXELS_PER_DISPLAY_PIXEL;
const MEDIUM_MAX_SIZE: usize = MEDIUM_RESOLUTION as usize / PIXELS_PER_DISPLAY_PIXEL;

const MAX_CACHE_ENTRIES: usize = 256;
const MAX_CACHE_BYTES: usize = 48 * 1024 * 1024; // 48 MiB of encoded thumbnails

/// Serialize Quick Look requests and skip queued rows that have scrolled away.
async fn row_thumbnail(file: FileEntry, resolution: u32) -> Option<String> {
    use futures::channel::oneshot;
    use std::{collections::VecDeque, sync::mpsc};
    type Job = (FileEntry, u32, oneshot::Sender<Option<String>>);
    static QUEUE: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            let mut cache = VecDeque::<(FileEntry, u32, Option<String>)>::new();
            let mut bytes = 0;
            for (file, size, reply) in rx {
                if reply.is_canceled() {
                    continue;
                }
                let src = if let Some((_, _, src)) = cache
                    .iter()
                    .rev()
                    .find(|(key, res, _)| key == &file && *res >= size)
                {
                    src.clone()
                } else {
                    let src = actions::thumbnail(&file, size)
                        .map(|png| format!("data:image/png;base64,{}", STANDARD.encode(png)));
                    bytes += src.as_ref().map_or(0, String::len);
                    cache.push_back((file, size, src.clone()));
                    while cache.len() > MAX_CACHE_ENTRIES || bytes > MAX_CACHE_BYTES {
                        if let Some((_, _, old)) = cache.pop_front() {
                            bytes -= old.as_ref().map_or(0, String::len);
                        }
                    }
                    src
                };
                let _ = reply.send(src);
            }
        });
        tx
    });
    let (tx, rx) = oneshot::channel();
    queue.send((file, resolution, tx)).ok()?;
    rx.await.ok().flatten()
}

#[component]
pub fn Thumbnail(entry: FileEntry, visible: bool, size: usize) -> Element {
    let resolution = if size <= SMALL_MAX_SIZE {
        SMALL_RESOLUTION
    } else if size <= MEDIUM_MAX_SIZE {
        MEDIUM_RESOLUTION
    } else {
        LARGE_RESOLUTION
    };
    let thumb = use_resource(use_reactive(
        (&entry, &visible, &resolution),
        |(file, visible, resolution)| async move {
            if !visible || file.is_cloud_only || file.kind != dewey_core::EntryKind::File {
                return None;
            }
            row_thumbnail(file.clone(), resolution)
                .await
                .map(|src| (file, src))
        },
    ));
    let thumbnail = thumb.read();
    let src = thumbnail
        .as_ref()
        .and_then(Option::as_ref)
        .filter(|(file, _)| file == &entry)
        .map(|(_, src)| src);
    let ext = entry
        .original_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .to_ascii_uppercase();
    let tint = match ext.as_str() {
        "PDF" => "border-rose-500 bg-rose-50 text-rose-800",
        "PNG" | "JPG" | "JPEG" | "HEIC" | "WEBP" | "SVG" => {
            "border-violet-500 bg-violet-50 text-violet-800"
        }
        "ZIP" | "TAR" | "PPTX" | "KEY" => "border-amber-500 bg-amber-50 text-amber-900",
        "CSV" | "XLS" | "XLSX" | "NUMBERS" => "border-emerald-500 bg-emerald-50 text-emerald-800",
        _ => "border-sky-500 bg-sky-50 text-sky-800",
    };
    rsx! {
        if let Some(src) = src {
            img { class: "shrink-0 object-contain rounded-md", style: "width: {size}px; height: {size}px", src: "{src}", alt: "{ext}" }
        } else {
            span { class: "{tint} shrink-0 rounded-md border-l-4 text-center font-bold truncate",
                style: "width: {size}px; line-height: {size}px; font-size: {size.clamp(40, 88) / 4}px", "{ext}" }
        }
    }
}
