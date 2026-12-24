#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Creates a Debian package and an archive. See ../README.md.
# Usage: build.sh [program] [output folder]
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
binary=${1:-$root/target/release/vertex-note}
output=${2:-$root/target/packages}
version=$(sed -n 's/^version = "\(.*\)"\r\?$/\1/p' "$root/Cargo.toml" | head -n 1)
machine=$(uname -m)
name=vertex-note-preview
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$output"

package=$work/package
share=$package/usr/share
install -Dm755 "$binary" "$package/usr/bin/$name"
strip "$package/usr/bin/$name"
install -Dm644 "$here/$name.desktop" "$share/applications/$name.desktop"
install -Dm644 "$here/$name.xml" "$share/mime/packages/$name.xml"
install -Dm644 "$root/ui/pixmaps/app.vertexnote.VertexNote.svg" "$share/icons/hicolor/scalable/apps/$name.svg"
install -Dm644 "$root/ui/pixmaps/app.vertexnote.VertexNote.png" "$share/icons/hicolor/256x256/apps/$name.png"
install -Dm644 "$root/LICENSE" "$share/doc/$name/copyright"

tar -C "$package" -czf "$output/$name-$version-linux-$machine.tar.gz" usr

# Libraries that are only loaded while running are not found this way, and added below.
mkdir "$work/debian"
touch "$work/debian/control"
# shellcheck disable=SC2086
libraries=$(cd "$work" && dpkg-shlibdeps -O ${SHLIBDEPS_OPTIONS:-} "$package/usr/bin/$name")
libraries=${libraries#shlibs:Depends=}

# A hyphen would separate the revision, and ~ sorts before the final version.
mkdir -p "$package/DEBIAN"
cat > "$package/DEBIAN/control" <<CONTROL
Package: $name
Version: ${version/-/\~}
Architecture: $(dpkg --print-architecture)
Maintainer: The VertexNote Team <vertex-note@users.noreply.github.com>
Section: editors
Priority: optional
Installed-Size: $(du -sk "$package/usr" | cut -f1)
Depends: $libraries, libvulkan1, libwayland-client0, libxkbcommon0, libxkbcommon-x11-0
Recommends: mesa-vulkan-drivers, xdg-desktop-portal
Homepage: https://github.com/saitatter/vertex-note
Description: Handwritten notes with precise, editable geometry
 Preview of the version that is written in Rust. It reads and writes the
 documents of Xournal++.
CONTROL
dpkg-deb --root-owner-group --build "$package" "$output/$name-$version-linux-$machine.deb" > /dev/null
ls -1 "$output"/$name-*
