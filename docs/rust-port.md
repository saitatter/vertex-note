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
| `vertex-app` | Undo history, tools, GPUI window | all of the above |

Only `vertex-app` knows about GPUI. This is deliberate: the API of GPUI is not stable yet, and
everything below the window can be tested without one, and be reused for export, thumbnails or another toolkit.

## Decisions

- **Pages are rasterized by `vertex-render`, not by GPUI.** GPUI has no multiply blending for highlighters, and
  export and screen have to look the same. Only the stroke being written is drawn by GPUI directly, and it is added
  to the bitmap of the page once it is finished.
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
  alternative that the AGPL now permits.
- **Damaged documents are never overwritten.** `Loaded::safe_to_overwrite` is only true if nothing was lost while
  reading; otherwise "Save" asks for a new name.
- **Plugins get a new API.** The Lua API of the C++ version is not carried over, so existing plugins, including those
  for Xournal++, have to be rewritten. This does not affect documents, which stay compatible.

## Status

Works: opening and saving all documents in `test/files`, all paper styles, PDF and image backgrounds, text, LaTeX
images, geometry (display only), pen with pressure (Windows), highlighter, stroke eraser, undo/redo, zoom.

Known gaps in what exists:

- Audio recordings inside of zip documents are not kept. Such documents count as damaged for the rule above.
- Text uses the line height of `cosmic-text`, not of Pango, so long texts are slightly off.
- The shell was only tested on Windows, and pens only with injected input rather than real hardware.

## Roadmap

Each step is a pull request of its own, with tests. The C++ code only receives fixes in the meantime.

1. **Foundation:** autosave and recovery after a crash, audio recordings kept in zip documents.
2. **Everyday writing:** selection with moving, scaling, copying and pasting; an eraser that cuts strokes; free choice
   of colors and widths; page operations and backgrounds; layers; editing of text and images; settings; touch
   gestures with palm rejection. Done when notes can be taken for a week without the Qt application.
3. **Geometry:** the shape tools on `vertex-geometry` with visible snapping, editing of vertices and constraints, and
   the 3D tools. The solver and snapping exist, but are not connected to the window yet.
4. **PDF:** text selection, search, links and outline; export to PDF, PNG and SVG (`krilla` is a candidate for
   writing PDF).
5. **Rest of the feature set:** audio (`cpal`), LaTeX, plugins, translations, configurable toolbars.
6. **Platforms:** pen pressure on macOS and X11, installers and updates, then removal of the C++ code.

Not verified yet, as it needs hardware or an installation: real pens in both applications, the Windows installer with
its file association, the macOS bundle, and the GPUI application on Linux and macOS.

## Checking against the C++ version

The C++ reader and writer served as reference: every test document was saved by C++ both directly and after a round
trip through Rust. The results are identical, except for the recording mentioned above.
