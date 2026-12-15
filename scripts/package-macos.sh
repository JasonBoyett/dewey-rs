#!/bin/bash
# Build the canonical Dioxus client and its matching local indexer.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c '
import json, sys
print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "dewey-dioxus"))')
arch=$(uname -m)
export CARGO_TARGET_DIR="$PWD/target"
cargo build --locked --release -p dewey-dioxus -p dewey-daemon

out="$PWD/target/dist"
mkdir -p "$out"
stage=$(mktemp -d "$out/build.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/Dewey.app"
bin="$app/Contents/MacOS"
resources="$app/Contents/Resources"
icons="$stage/Dewey.iconset"
mkdir -p "$bin" "$resources" "$icons"
install -m 755 target/release/dewey-dioxus "$bin/Dewey"
install -m 755 target/release/dewey-daemon "$bin/dewey-daemon"
for exe in "$bin"/*; do
    lipo "$exe" -verify_arch "$arch"
    strip -x "$exe"
done

png=crates/dewey-dioxus/assets/Icon.png
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$png" --out "$icons/icon_${size}x${size}.png" >/dev/null
    sips -z "$((size*2))" "$((size*2))" "$png" --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$resources/Dewey.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleName</key><string>Dewey</string>
    <key>CFBundleDisplayName</key><string>Dewey</string>
    <key>CFBundleIdentifier</key><string>com.jasonboyett.dewey</string>
    <key>CFBundleExecutable</key><string>Dewey</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleIconFile</key><string>Dewey.icns</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSDocumentsFolderUsageDescription</key><string>Dewey indexes files in Documents for local search and previews.</string>
    <key>NSDownloadsFolderUsageDescription</key><string>Dewey indexes files in Downloads for local search and previews.</string>
    <key>NSDesktopFolderUsageDescription</key><string>Dewey indexes files on your Desktop for local search and previews.</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$bin/dewey-daemon"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

archive="Dewey-$version-macOS-$arch.zip"
ditto -c -k --keepParent --norsrc "$app" "$stage/$archive"
mv "$stage/$archive" "$out/$archive"
cd "$out"
shasum -a 256 "$archive" > "$archive.sha256"
echo "Created $out/$archive and SHA-256 checksum"
