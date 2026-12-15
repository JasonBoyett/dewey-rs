# Dewey the Digital Librarian spec

Dec 15, 2026 @Jason Boyett

## Overview

Dewey is a native desktop file organiser written in Rust that never moves, links or otherwise touches files. It finds the files people scatter around their home folder and builds a map of them in its own index, sorted into one tidy library by category, which people browse through Dewey's own UI.

- **Native binaries only.** Both UIs ship as native desktop apps for macOS, Windows and Linux. There is no web or WASM target.
- **Two UIs, one core.** The same app is built twice, once in Dioxus (Dioxus Native) and once in GPUI, to compare the frameworks. Each UI is its own crate over a shared core.
- **Hands off the originals.** Dewey writes only to its own SQLite index. It never moves, renames, links to or deletes a user's file, so the library is a view that can be rebuilt at any time.
- **Light footprint.** The always-on part is a small daemon. Memory use should stay low, which is why the index lives in SQLite rather than in memory.

## Platforms and permissions

Dewey targets macOS, Windows and Linux. Its scope is the user's home folder minus app data. Anything that needs elevated permission to read is treated as not Dewey's business and skipped, with the exceptions in the table below.

| Platform | Skipped by default | Setup step |
| --- | --- | --- |
| macOS | ~/Library and other app data; anything needing Full Disk Access (never requested) | Ask for Documents, Downloads and Desktop access through the standard privacy prompts. These are essential, not optional. |
| Windows | AppData and other app data | One admin prompt during setup that grants the user permanent symlink rights (or enables Developer Mode), so later scans run without elevation. |
| Linux | Dot-directories such as ~/.config, ~/.cache, ~/.local | Offer to raise the inotify watch limit with sensible defaults. If declined, rely on the scheduled scans. |

If a folder or file returns a permission error during a scan, Dewey logs it once and moves on.

## Library layout and naming

The library is a hidden `.dewey` folder in the platform data directory (XDG data dir on Linux, the equivalent on macOS and Windows, via the `directories` crate). It holds one folder per category, arranged inside by that category's layout strategy (see Key types).

- **Built-in categories:** Documents, Images, Music, Video, Code.
- **Custom categories:** users can create their own in settings, each defined by a list of file extensions (for example, 3D Models for `.stl` and `.obj`).
- **Grouped by category, not file type.** PDFs and Word files sit side by side in Documents; JPEG, PNG and WebP sit together in Images.
- **Name clashes:** when two files share a name, prefix each link with its source folder name, such as `Work - resume.pdf`. If the folder names also clash, add more of the path until the names are unique.
- **The library is a map.** Each file gets a row in the index with its category and its place in the library view (a virtual path, such as `Documents/D/Downloads - resume.pdf`). Nothing is created on disk. Open and Reveal act on the original file.
- **No visible shortcut.** The earlier idea of a shortcut in the home folder is dropped, since there is no library folder on disk to point at.

## Scanning, categorization and code detection

A scan walks the home folder recursively, skips excluded paths, assigns each matching file to a category by extension, and updates its row in the index. Scans are diffs: unchanged files produce no events and no writes.

**Default extensions**

| Category | Extensions |
| --- | --- |
| Documents | pdf, doc, docx, odt, rtf, txt, md, xls, xlsx, ods, ppt, pptx, odp, pages, numbers, key |
| Images | jpg, jpeg, png, webp, gif, heic, tiff, bmp, svg |
| Music | mp3, flac, m4a, aac, ogg, wav, opus |
| Video | mp4, mov, mkv, webm, avi, m4v |
| Code | Whole project folders, plus loose source files (see below) |

**Code detection** uses confidence, so a single stray file never turns a whole folder into code.

1. **Project markers are proof.** A folder containing `.git`, `Cargo.toml`, `package.json`, `go.mod`, `pyproject.toml`, `node_modules` or similar is a code project. Dewey links the whole folder into Code and does not descend into it.
2. **Loose source files are a hint.** A `.js`, `.rs`, `.go`, `.py`, `.json` or similar file prompts Dewey to look one level deeper. If it keeps finding code, it treats the folder as a project.
3. **Otherwise it is a stray file.** If the hint is not confirmed, that single file is linked into Code on its own and the rest of the folder is categorised normally.

## Daemon, watching and index

A small daemon starts at login and keeps the library in sync. The UI is a separate app that opens on demand.

- **File events:** watch the root folders recursively with the `notify` crate (FSEvents, ReadDirectoryChangesW, inotify), never one watch per linked file.
  - Rename within watched folders: update the row, recomputing its name prefix.
  - Delete: remove the row.
  - Create: categorise and add the new file. A move between watched folders arrives as a delete plus a create, which is handled naturally.
  - Changes are batched (2 seconds of quiet, capped at 30). Each batch rescans only the changed paths and writes only the rows that differ.
  - A file moved somewhere unwatched (an external drive, say) simply drops out of the library.
  - After each batch the daemon pushes the changes to subscribed UIs, then a finished notice. The UI reloads its visible page then; it does not rebuild on every file event.
- **Backstop scans:** a full scan on daemon startup and once a day, to catch missed events. Lost watcher events also trigger a full scan.
- **Health check:** on a timer (default hourly, at least once a minute) the daemon stats every indexed row and refreshes entries that changed, went missing, or were replaced.
- **Index:** a SQLite database (`rusqlite` with the bundled feature) recording each file's identity, its original path, its library path, category, size and modified time. The index is the library.
- **Search:** an FTS5 trigram index narrows candidates, then a fuzzy matcher (such as `nucleo`) ranks only those results, so the full list never sits in memory.
- **Local socket:** the UI talks to the daemon over a local socket using the `interprocess` crate (Unix sockets on macOS and Linux, named pipes on Windows). It carries search queries, settings changes, rescan requests and live update notifications.
- **Login start:** launchd agent on macOS, a Run key or scheduled task on Windows, a systemd user unit or XDG autostart entry on Linux.

**File identity.** Dewey never hashes file contents. Each file is identified by its OS file ID plus its creation time, which survives edits, renames and moves on the same drive.

- macOS and Linux: device and inode number, plus creation (birth) time.
- Windows: volume serial and file ID, plus creation time.
- Pairing the ID with creation time guards against the OS reusing an ID after a file is deleted.
- When a file's original path disappears, the scan matches the stored identity against new files to tell a move from a delete.

**Cloud placeholders.** Reading metadata never triggers a download, so scanning is safe for files offloaded to iCloud (Optimise Mac Storage) or OneDrive (Files On-Demand). Each file record carries an `is_cloud_only` field, set from metadata during the walk and refreshed on file events.

- macOS: the dataless flag in file attributes, plus legacy `.icloud` stub files.
- Windows: the recall-on-data-access attribute (`FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`) and related placeholder attributes.
- Thumbnails: for cloud-only files, use only an already-cached OS thumbnail and never request a fresh one, since that can make the OS download the file.
- UI: show a small cloud badge on cloud-only files, so the user knows opening one will download it first.

## UI

Both UIs implement the same two areas: file viewing and settings. Feature parity matters more than polish, since the point is to compare the frameworks.

**File viewing**

- Category sidebar with an All view.
- Grid (thumbnails) and list (name, source folder, size, modified date) with a toggle.
- Fuzzy search on file names, scoped to the current category, or across everything from the All view.
- Open a file with its default app, and an Open in Finder / Open in File Manager / Open in Explorer button for both the library and a file's original location.
- Thumbnails borrowed from the OS: Quick Look on macOS, the Windows shell thumbnail cache, and the freedesktop thumbnail cache on Linux, with a plain file-type icon when nothing is cached. Cache thumbnails on disk and load only what is on screen.

**Settings**

- Categories: edit built-in extension lists, add and remove custom categories.
- Excluded folders.
- Backstop scan schedule (default daily), health check interval (default hourly), and a Rescan now button.
- Daemon status, with a start-at-login toggle.

**First-run setup** walks through the platform permission steps described above.

## Workspace architecture

One Cargo workspace with four crates. All logic lives in the core so the two UIs stay thin and directly comparable.

| Crate | Kind | Responsibility |
| --- | --- | --- |
| `dewey-core` | library | Categories, scanner, code detection, link naming, the library map, SQLite index and search, the `Library` interface for UIs, socket protocol types, settings |
| `dewey-daemon` | binary | Runs at login; file watching, scheduled scans, serves the local socket |
| `dewey-dioxus` | binary | Dioxus Native desktop UI, talks to the daemon over the socket |
| `dewey-gpui` | binary | GPUI desktop UI, talks to the daemon over the socket |

The UIs never touch the file system or the database directly; everything goes through the daemon. Neither UI crate builds for WASM.

**Build order.** Both UI crates live on `main`; there are no per-framework branches.

1. Build `dewey-core` and `dewey-daemon` first, with their tests passing, so the core is stable before any UI depends on it.
2. Build `dewey-dioxus` against the finished core.
3. Build `dewey-gpui` against the same core.

Which UI ships as the default in the installers is decided later, once both exist.

## Key types

These live in `dewey-core`. The guiding rule is a small blast radius: records point at each other by stable numeric IDs, so renaming or reconfiguring something touches one row, not thousands.

```rust
/// Stable OS identity. Inode numbers are only unique per volume, so the volume is part of the key.
/// Created time guards against the OS reusing an ID after a delete.
pub struct FileId {
    pub volume_id: u64,
    pub file_id: u128,      // inode on macOS/Linux, file ID on Windows
    pub created: SystemTime,
}

pub struct CategoryId(pub u32);

pub struct FileEntry {
    pub id: FileId,
    pub original_path: PathBuf,
    pub link_path: PathBuf,
    pub name: String,
    pub category: CategoryId,
    pub size: u64,
    pub modified: SystemTime,
    pub is_cloud_only: bool,
}

/// Linked once as a whole folder; kept separate from FileEntry because it behaves differently.
pub struct CodeProject {
    pub root: PathBuf,
    pub link_path: PathBuf,
    pub marker: ProjectMarker,
}

pub enum ProjectMarker { Git, Cargo, Npm, GoMod, Python, Other(String) }

pub struct Category {
    pub id: CategoryId,
    pub name: String,
    pub icon: String,
    pub extensions: Vec<String>,
    pub built_in: bool,
    pub settings: CategorySettings,
}

/// Per-category options the user can adjust in settings.
pub struct CategorySettings {
    pub layout: LayoutStrategy,
    pub enabled: bool,
    pub min_size_bytes: Option<u64>,
    pub default_view: ViewMode,
}

/// How links are arranged inside a category's folder.
pub enum LayoutStrategy {
    Flat,              // all links in one folder
    ByYear,            // 2024/, 2025/ ... from created time
    ByYearMonth,       // 2025/2025-03/ ...
    Alphabetical,      // A/, B/ ... #/ for digits and symbols
    ByExtension,       // pdf/, docx/ ...
    BySourceFolder,    // mirrors the parent folder name
}

pub enum ViewMode { Grid, List }

pub struct Settings {
    pub scan_roots: Vec<PathBuf>,
    pub exclusions: Vec<PathBuf>,
    pub categories: Vec<Category>,
    pub scan_interval: Duration,     // default 24h, plus a scan on startup
    pub library_root: PathBuf,
    pub show_home_shortcut: bool,
}

/// Sent by the UI over the socket.
pub enum Request {
    Search { query: String, category: Option<CategoryId> },
    ListCategory { category: CategoryId },
    GetSettings,
    UpdateSettings(Settings),
    ScanNow,
}

/// Pushed by the daemon over the socket.
pub enum Event {
    FileAdded(FileEntry),
    FileRemoved(FileId),
    FileMoved { id: FileId, new_path: PathBuf },
    ScanProgress { scanned: u64, linked: u64 },
    ScanFinished,
}
```

- Category folders on disk use the category's display name. Renaming a category renames its one folder; file rows keep pointing at the same `CategoryId`.
- Changing a category's `LayoutStrategy` remaps that category straight away when the daemon receives the settings update, rather than waiting for the next scan. The UI shows progress via `ScanProgress` events.
- Suggested defaults: Images and Video use `ByYear`, Documents use `Alphabetical`, Music and Code use `Flat`.

## Testing strategy

All file system access in `dewey-core` goes through injected traits, so the scanner, code detection, link naming, layouts and index can be tested against an in-memory file system with no disk access. The core only reads the file system; the one write path left is removing symlinks made by older versions.

```rust
/// Everything the core reads from or writes to disk.
pub trait FileSystem: Send + Sync {
    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>>;
    fn metadata(&self, path: &Path) -> io::Result<FileMeta>;   // size, times, FileId, is_cloud_only, is_dir
    fn read_link(&self, path: &Path) -> io::Result<PathBuf>;
    /// Only for removing symlinks left by older versions. Never creates one.
    fn remove_link(&self, link: &Path) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;
}

/// Source of file change events (wraps `notify` in production).
pub trait EventSource: Send {
    fn watch(&mut self, roots: &[PathBuf]) -> Result<Receiver<FsEvent>>;
}

/// Time, so scan schedules and layouts by date are deterministic.
pub trait Clock: Send + Sync {
    fn now(&self) -> SystemTime;
}
```

- **Production:** `RealFs` (with per-platform code for file IDs, cloud flags and Windows symlink rights), `NotifyEvents`, `SystemClock`.
- **Tests:** `MockFs`, an in-memory tree that tracks files, folders, symlinks, file IDs, times and cloud flags, and records every write so tests can assert that Dewey changed nothing. Also `MockEvents`, which tests push events into by hand, and `FixedClock`.
- **Permission errors:** `MockFs` can mark any path as permission-denied, to test that Dewey skips it and carries on.
- **The core never touches the original files.** `MockFs` panics on any write outside the library root, which turns that rule into a test.

**Mock file setups** are built with a small fixture builder, so each test reads like the folder tree it describes:

```rust
let fs = MockFs::builder()
    .home("/home/mom")
    .file("Downloads/resume.pdf")
    .file("Documents/Work/resume.pdf")          // name clash
    .file("Desktop/IMG_2041.HEIC").created("2024-06-01")
    .cloud_only("Documents/taxes-2023.pdf")
    .dir("projects/dewey").with(".git").with("Cargo.toml").file("src/main.rs")
    .file("Downloads/stray.js")                 // loose source file
    .denied("Library/Private")
    .build();
```

**Test layers**

1. **Unit tests** in `dewey-core` against `MockFs`: categorisation, code detection confidence, clash naming, every `LayoutStrategy`, recovery by `FileId`, rename and move events, cloud-only handling, package folders.
2. **Named scenario fixtures** reused across tests, such as a messy home folder modelled on a real poor-file-hygiene user, a developer home full of repos, and a mostly cloud-offloaded Mac.
3. **Integration tests** with `RealFs` in a temporary directory (`tempfile`), run in a GitHub Actions matrix on hosted macOS, Windows and Linux runners (free for a public repo, no Docker or local VMs needed), to check real file IDs, the map and watcher events, and that nothing is written. Windows CI runs with Developer Mode enabled.
4. **Daemon protocol tests:** spin up the daemon over `MockFs` and drive it through the socket with `Request` messages, asserting the `Event` stream.

The UI crates are kept thin enough that they need little more than smoke tests.

## CI and workflow

GitHub Actions runs two separate jobs on every pull request, each as a matrix over hosted `macos-latest`, `windows-latest` and `ubuntu-latest` runners.

| Job | What it does | Catches |
| --- | --- | --- |
| Full build | `cargo build --release --workspace` for every crate, both UIs included, plus `cargo clippy` | Platform-specific compile errors, such as `cfg(windows)` code that never builds on a Mac |
| Tests | Unit, scenario, integration and daemon protocol tests | Runtime differences: file IDs, watcher events, the index on each platform |

The two jobs are kept apart so a compile failure on one platform is visible at a glance, separate from test failures.

**Branches and agent workflow.** Work happens on feature branches that merge into `dev`, and `dev` merges into `main`. The agent never merges directly.

| Merge | Must pass |
| --- | --- |
| Feature branch → `dev` | Full build and tests on the working OS (the platform the agent is developing on) |
| `dev` → `main` | Full build and tests on all three platforms |

The agent pushes its branch, opens a pull request into `dev`, reads any failure logs with the GitHub CLI (`gh run view --log-failed`), and fixes them until the required checks are green. Failures on the other two platforms are visible on every pull request but only block the merge into `main`.

## Safety rules

- **Dewey writes only to its index.** Layout changes and rescans rewrite rows, never files. The only file system writes are removals of symlinks left by older versions, which remove the link itself and never its target, and never run a recursive delete.
- **No loops.** The scanner never follows symlinks or junctions.
- **Originals are read-only to Dewey.** Enforced in tests by `MockFs`, which fails on any write outside the library root.

## Install and uninstall

The uninstall logic lives in Dewey itself as a `dewey-daemon uninstall` command, so every platform cleans up the same way. It:

1. Stops the daemon and removes its login item (launchd agent, Windows Run key or scheduled task, systemd user unit or autostart entry).
2. Removes any symlinks left by older versions, never their targets, and the empty folders they sat in.
3. Deletes the index and thumbnail cache, and asks whether to keep settings.

| Platform | Package | How uninstall is reached |
| --- | --- | --- |
| Windows | Installer (MSI via `cargo-wix`, or Inno Setup) | Registers in Settings > Apps, which runs the uninstall command, then removes the binaries |
| macOS | Signed .dmg with the app bundle | macOS has no uninstaller convention, so an Uninstall Dewey button in settings runs the command before the user bins the app |
| Linux | .deb, .rpm and an AppImage or Flatpak | Package removal script runs the command; the settings button also works |

The Uninstall Dewey button in settings exists on every platform.

## Out of scope

- Web or WASM builds of either UI.
- Moving, renaming or deleting original files.
- Full Disk Access on macOS, or anything else requiring elevated read permission.
- Mobile, for this version. See Future ideas.

## Open questions

- Should Desktop be included in the default scan roots on every platform?
- Should hidden files and dot-folders inside the home folder ever be scanned?

## Future ideas

**Mobile Dewey (iOS and Android).** A slimmed-down app built on the same index.

- The user grants access to folders such as Downloads once through the system folder picker. Dewey keeps a persistent bookmark (a security-scoped bookmark on iOS, a persisted Storage Access Framework URI on Android), which covers every subfolder.
- Photos and videos need their own permission (the Photos library on iOS, MediaStore on Android).
- No always-on daemon. Dewey scans when opened and occasionally through background tasks.
- Dewey presents its own categorised, searchable catalogue in-app, as the desktop apps do.
- Caveat: files in iCloud Drive or other cloud folders may be placeholders that are not downloaded locally.
