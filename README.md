# Dewey the Digital Librarian

Dewey is a native desktop file browser. Search by name, filter by file type, and preview files in a list or grid. The library is a local index; the originals stay where they are.

**[Download Dewey for macOS](https://github.com/JasonBoyett/dewey-rs/releases/latest)**

Unzip the archive, move `Dewey.app` to Applications, and open it. The app starts its bundled indexer automatically. The initial release is for Apple silicon and is ad-hoc signed, not notarized. macOS may block it on first launch.

On first launch Dewey scans your home folder, skipping hidden files and `~/Library` by default. macOS may ask for access to folders. Dewey stores its index and settings in `~/Library/Application Support/dewey-daemon/`.

## Development

`dewey-dioxus` is the canonical UI. `dewey-gpui` is experimental. With Rust stable and Xcode command-line tools installed, run these commands in separate terminals:

```sh
cargo run --locked --release -p dewey-daemon -- serve
cargo run --locked --release -p dewey-dioxus
```

The compiled stylesheet is checked in. After editing Tailwind classes, run `npm ci` and `npm run build:css` in `crates/dewey-dioxus/tailwind` and commit the updated `assets/app.css`.

## Release

On macOS, run `cargo test --locked --workspace` and `bash scripts/package-macos.sh`. The script uses the workspace version to build a native-architecture ZIP and SHA-256 checksum in `target/dist/`. It bundles the Dioxus UI, the matching daemon, and the app icon.

For each new version, update the workspace version and lockfile, commit to `main`, then tag the tested commit `vX.Y.Z`. Publish the matching ZIP and checksum as GitHub Release assets.
