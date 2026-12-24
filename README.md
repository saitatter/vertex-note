# VertexNote

[![Build](https://github.com/saitatter/vertex-note/actions/workflows/continuous-integration.yml/badge.svg)](https://github.com/saitatter/vertex-note/actions/workflows/continuous-integration.yml)
[![Release](https://img.shields.io/github/v/release/saitatter/vertex-note?label=release)](https://github.com/saitatter/vertex-note/releases)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)

Handwritten notes with precise geometry. VertexNote is a fork of
[Xournal++](https://github.com/xournalpp/xournalpp) that keeps its pen, PDF annotation and `.xopp` files, and adds
vertices, edges, snapping and constraints for diagrams, technical sketches and constructions.

> **Moving to Rust.** The application below is written in C++ and Qt. A port to Rust and
> [GPUI](https://github.com/zed-industries/gpui) is being built next to it, see [Rust port](#rust-port).

## Features

**Notes**

- Pressure-sensitive pen, highlighter and eraser, with shape recognition
- PDF annotation, text, images, LaTeX and audio recordings
- Layers, page templates, search, printing and PDF export
- Lua plugins

**Geometry**

- Lines, polylines, rectangles, arcs, circles and construction geometry, drawn by clicking exact points
- Snapping to the grid, vertices, midpoints, edges and intersections
- Selection and editing of vertices, edges, faces and whole objects
- Constraints: coincident, horizontal, vertical, parallel, perpendicular, equal length, fixed length, fixed angle,
  radius and point on edge
- First 3D tools: vertices and edges with a position in space, projected onto the page

Geometry is saved inside regular `.xopp` files. Xournal++ opens them as well and shows the geometry as strokes.

## Install

Download the installer or the portable version for Windows, or the Linux packages, from
[Releases](https://github.com/saitatter/vertex-note/releases). What comes next is on `main` and has to be built.

## Build

**Windows**, after [installing the dependencies](docs/windows-mingw64.md) with MSYS2 (UCRT64):

```powershell
.\scripts\mingw64-dev.ps1 run    # or: build, test
```

**Linux and macOS**, with CMake, Ninja, a C++20 compiler, Qt 6, Poppler, qpdf, libzip, libxml2, Lua, PortAudio and
libsndfile:

```sh
cmake -S . -B build -G Ninja -DENABLE_QT_SHELL=ON -DENABLE_GTEST=ON
cmake --build build --target vertexnote-qt-shell test-units
./build/test/test-units
```

## Rust port

![The Rust port with an Xournal++ document](docs/images/rust-port.png)

The port has the features above except printing and page templates, and [plugins](docs/plugins.md) of its own. It is not released yet, and
was hardly tried with real pens. On Windows, it needs nothing but [Rust](https://rustup.rs):

```sh
cargo run --release -p vertex-app -- document.xopp
```

Linux also needs the libraries that [rust.yml](.github/workflows/rust.yml) installs.
[docs/rust-port.md](docs/rust-port.md) has the design, the known gaps and the roadmap.

## Documentation

- [Architecture of the geometry model](docs/vertex-note-architecture.md)
- [Rust port](docs/rust-port.md)
- [Development on Windows](docs/windows-mingw64.md)
- [Licensing](docs/licensing.md)
- [Contributing](CONTRIBUTING.md) and [rules for coding agents](AGENTS.md)
- [Changelog](CHANGELOG.md)

## License

VertexNote as a whole is distributed under the [GNU AGPL, version 3 or later](LICENSE). Code inherited from
Xournal++ stays under GPL-2.0-or-later, and some icons have licenses of their own. See
[docs/licensing.md](docs/licensing.md).

## Credits

VertexNote is built on the work of the [Xournal++](https://github.com/xournalpp/xournalpp) contributors, and on
Xournal by Denis Auroux.

## Support

If VertexNote is useful to you, you can support ongoing development on Ko-fi:

[![Support me on Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/saitatter)
