# Rust port

VertexNote is being ported from C++/Qt to Rust with [GPUI](https://github.com/zed-industries/gpui) as UI toolkit.
The Qt application stays the supported one until the port has caught up. Both share the `.xopp` format, so
documents can be opened in either of them at any time.

## Crates

| Crate | Purpose | Depends on |
| --- | --- | --- |
| `vertex-geometry` | Geometry objects, constraint solver, snapping | nothing |
| `vertex-xopp` | Document model, reading and writing `.xopp`/`.xoj` | `vertex-geometry` |
| `vertex-render` | Draws pages, or parts of them, into bitmaps on the CPU | `vertex-xopp` |
| `vertex-edit` | Undo history, tools, and selections | `vertex-render` |
| `vertex-export` | Writes pages as PDF, SVG, and PNG | `vertex-render` |
| `vertex-audio` | Records and plays sound | nothing |
| `vertex-plugin` | Runs plugins in a sandbox | `vertex-edit` |
| `vertex-app` | GPUI window | all of the above |

Only `vertex-app` knows about GPUI. This is deliberate: the API of GPUI is not stable yet, and
everything below the window can be tested without one, and be reused for export, thumbnails or another toolkit.

## Decisions

- **Pages are rasterized by `vertex-render`, not by GPUI.** GPUI has no multiply blending for highlighters, and
  export and screen have to look the same. Only the stroke being written is drawn by GPUI directly, until
  the bitmap of the page contains it. Selections that are moved are shown as an image, and hidden in the page meanwhile.
- **The window never waits for a drawing.** `vertex-app/src/tiles.rs` splits the pages into tiles, which a thread draws
  from a copy of the page. Elements are shared between copies, so that these are cheap. Until a tile is ready, the one
  of the previous zoom level or revision is shown.
- **Lines below one pixel are filled as outlines.** `tiny-skia` has a separate way to stroke them, which garbles them
  at the edges of a bitmap and would make the borders of the tiles visible.
- **Pen pressure does not come from GPUI**, which only reports pens as mice on Windows and Linux.
  `vertex-app/src/pen.rs` reads the window messages (`WM_POINTER*`) before GPUI does. Other platforms need the same:
  `NSEvent` monitors on macOS, XInput2 on X11. Wayland offers no way around the toolkit, so it needs a change in GPUI,
  which is postponed: strokes have a constant width there.
- **PDF pages are drawn by `hayro`**, which is written in Rust. Should its fidelity not suffice, MuPDF is an
  alternative that the AGPL now permits. `vertex-render/src/reading.rs` uses the same interpreter to collect text with
  its positions, links, and the outline.
- **PDFs are written by `krilla`**, which embeds pages of the annotated PDF as they are. If one of them cannot be
  embedded, the backgrounds are included as images instead. Tests draw every exported document again and compare it.
- **Links from PDFs only open web pages and mail**, as documents may come from anyone.
- **Damaged documents are never overwritten.** `Loaded::safe_to_overwrite` is only true if nothing was lost while
  reading; otherwise "Save" asks for a new name.
- **Everything with a name is a command.** `vertex-app/src/commands.rs` lists them with label, icon, and shortcut.
  Menus, the toolbar, and the settings refer to their ids.
- **The settings are separate from those of the Qt application**, in `vertexnote.toml` of the configuration directory.
  `VERTEXNOTE_HOME` names another directory for settings and backups; use it whenever the application is tested.
- **The English text is the key of a translation.** `crates/vertex-app/locales` has a file for every other language,
  and a test fails if one of them lacks something.
- **Plugins get a new API.** The Lua API of the C++ version is not carried over, so existing plugins, including those
  for Xournal++, have to be rewritten. This does not affect documents, which stay compatible.

## Status

Works:

- Documents: opening and saving everything in `test/files`, annotating PDFs, backups and recovery after a crash.
- Writing: pen with pressure (Windows), highlighter, erasers, laser pointer, shapes and their recognition, text,
  images, selections with moving, scaling, rotating, copying and pasting.
- Written strokes are smoothed when the pen is lifted: mice only know whole pixels, which would become visible when
  zooming in later. No point moves by more than what was visible while writing, see `vertex-edit/src/smooth.rs`.
- Pages and layers: adding, removing, moving, and duplicating them; page formats and backgrounds; thumbnails.
  The sidebar and the menu below the pages show the layers, which can be hidden like the background.
- Fonts are chosen in a dialog with a sample. All weights are read and written like Pango does it.
- Handwriting becomes text, digits and letters alike, with the recognizers that Windows has installed. The shape
  recognizer does this once the pen rests, and what it looks for can be chosen next to it.
- Geometry: drawing with snapping, editing of vertices, edges, faces, and constraints, boxes and extrusion.
- Pens with pressure and eraser on Windows, macOS, and Linux with X11. With Wayland they write like a mouse.
- Fingers move and zoom, or write; they are ignored while a pen is close (Windows).
- [Packages](../packaging/README.md) for Windows, Linux, and macOS, and an optional check for new releases.
- PDFs: selecting, copying, and marking text, links, the table of contents, searching in PDFs and own texts.
- Export of chosen pages as PDF, PNG, and SVG.
- Audio: recording to Ogg Vorbis, and playing from the moment when an element was written.
- Formulas through an installed LaTeX, with the template of the C++ version; `latex_template` in the settings replaces it.
- [Plugins](plugins.md) in a sandbox, with an interface of their own.
- Menus, toolbar, and the bar below the pages are arranged like in the C++ version and use its colored icons. The
  workspaces for writing, geometry, and 3D have toolbars of their own.
- A light and a dark theme, whose colors are in `vertex-app/src/look.rs`. The one of the system is the standard.
- Settings; shortcuts and toolbars that can be changed in a dialog; English and Romanian.

Known gaps in what exists:

- Handwriting is only read on Windows. Shapes win over text from 40 points on, so that a large zero becomes a circle
  unless only text is wanted.
- Text uses the line height of `cosmic-text`, not of Pango, so long texts are slightly off.
- SVG files contain PDF backgrounds and formulas as images. There is no printing; export a PDF instead.
- There are no page templates (`.xopt`), and no setsquare and compass.
- Geometry only merges with what it touches if both have the same color and width.
- Pens were only tested on Windows, and with injected input rather than real hardware.

## Roadmap

The C++ code only receives fixes in the meantime.

1. **Hardware:** trying pens, touch screens, and microphones on all platforms, and fixing what shows up.
2. **Wayland:** pressure of pens, which GPUI does not report. Postponed.
3. **Switch:** releases with the packages of the Rust version instead of the C++ one, then removal of the C++ code.

Not verified yet, as it needs hardware: recording from a real microphone in the port, real pens and touch screens in
both applications, and using the port on a Mac.

## Checking against the C++ version

The C++ reader and writer served as reference: every test document was saved by C++ both directly and after a round
trip through Rust. The results are identical, except for the recording mentioned above.
