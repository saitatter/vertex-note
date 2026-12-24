#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Creates the application and a disk image. See ../README.md.
# Usage: build.sh [program] [output folder]
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
binary=${1:-$root/target/release/vertex-note}
output=${2:-$root/target/packages}
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n 1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$output"

app="$work/VertexNote Preview.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$binary" "$app/Contents/MacOS/vertex-note"
cp "$root/mac-setup/icon/vertex-note.icns" "$root/LICENSE" "$app/Contents/Resources/"

# Templates and documents of Xournal are only for the C++ version.
plist=$app/Contents/Info.plist
cp "$root/mac-setup/Info.plist" "$plist"
change() { /usr/libexec/PlistBuddy -c "$1" "$plist"; }
change "Set :CFBundleExecutable vertex-note"
change "Set :CFBundleIdentifier app.vertexnote.VertexNotePreview"
change "Set :CFBundleName VertexNote Preview"
change "Set :CFBundleDisplayName VertexNote Preview"
change "Set :CFBundleShortVersionString ${version%%-*}"
change "Set :CFBundleVersion ${version%%-*}"
change "Set :LSArchitecturePriority:0 $(uname -m)"
change "Add :NSMicrophoneUsageDescription string Records sound while you write, if you start a recording."
change "Delete :CFBundleDocumentTypes:2"
change "Delete :CFBundleDocumentTypes:1"
plutil -lint "$plist"

# Without a certificate, the first start needs a right click and "Open".
codesign --force --sign - "$app"
codesign --verify --strict "$app"

image=$output/vertex-note-preview-$version-macos-$(uname -m).dmg
mkdir "$work/image"
mv "$app" "$work/image/"
ln -s /Applications "$work/image/Applications"
hdiutil create -quiet -ov -fs HFS+ -format UDZO -volname "VertexNote Preview" -srcfolder "$work/image" "$image"
ls -1 "$image"
