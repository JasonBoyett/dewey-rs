//! Dewey's native window and platform-specific icon setup.
use dioxus_native::winit::dpi::LogicalSize;
use dioxus_native::{Config, WindowAttributes};

mod app;
mod display;
mod file_row;
mod files;
mod library;
mod preview;
mod sidebar;
mod thumbnail;
mod toolbar;
mod view;

const APP_ICON: &[u8] = include_bytes!("../assets/Icon.png");

// macOS uses an application-wide Dock icon rather than winit's per-window icon.
#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let mtm = MainThreadMarker::new().expect("Dewey UI runs on the main thread");
    let data = NSData::with_bytes(APP_ICON);
    let image = NSImage::initWithData(NSImage::alloc(), &data).expect("Invalid Dewey icon");
    // SAFETY: AppKit requires a non-null image and a call on the main thread.
    unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
}

/// The macOS bundle carries its own helper. A standalone development daemon
/// can also serve the app; only a child we start inherits our lifetime.
#[cfg(target_os = "macos")]
fn start_bundled_daemon() -> std::io::Result<Option<std::process::Child>> {
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};

    let exe = std::env::current_exe()?;
    if !exe.ends_with("Contents/MacOS/Dewey") {
        return Ok(None);
    }
    let loc = dewey_core::Locations::resolve().map_err(std::io::Error::other)?;
    if UnixStream::connect(loc.socket).is_ok() {
        return Ok(None);
    }
    Command::new(exe.with_file_name("dewey-daemon"))
        .args(["serve", "--while-stdin-open"])
        .stdin(Stdio::piped())
        .spawn()
        .map(Some)
}

fn main() {
    #[cfg(target_os = "macos")]
    let _daemon = start_bundled_daemon().expect("Cannot start the bundled Dewey daemon");
    let window = WindowAttributes::default()
        .with_title("Dewey the Digital Librarian")
        .with_surface_size(LogicalSize::new(1100.0, 720.0));
    #[cfg(not(target_os = "macos"))]
    let window = {
        use dioxus_native::winit::icon::Icon;
        let rgba = image::load_from_memory(APP_ICON)
            .expect("Invalid Dewey icon")
            .into_rgba8();
        let (width, height) = rgba.dimensions();
        let icon =
            Icon::from_rgba(rgba.into_raw(), width, height).expect("Invalid icon dimensions");
        window.with_window_icon(Some(icon))
    };
    let config = Config::new().with_window_attributes(window);
    dioxus_native::launch_cfg(
        app::app,
        vec![],
        vec![Box::new(config) as Box<dyn std::any::Any>],
    );
}
