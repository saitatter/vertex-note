# Rust port

VertexNote is being ported from C++/Qt to Rust with [GPUI](https://github.com/zed-industries/gpui) as UI toolkit.
The Qt application stays the supported one until the port has caught up. Both share the `.xopp` format, so
documents can be opened in either of them at any time.

## Crates

| Crate | Purpose | Depends on |
| --- | --- | --- |
| `vertex-geometry` | Geometry objects, constraint solver, snapping | nothing |
| `vertex-xopp` | Document model, reading and writing `.xopp`/`.xoj` | `vertex-geometry` |
| `vertex-render` | Draws pages into bitmaps on the CPU | `vertex-xopp` |
| `vertex-app` | Undo history, tools, GPUI window | all of the above |

Only `vertex-app` knows about GPUI. This is deliberate: the API of GPUI is not stable yet, and
everything below the window can be tested without one, and be reused for export, thumbnails or another toolkit.

## Decisions

- **Pages are rasterized by `vertex-render`, not by GPUI.** GPUI has no multiply blending for highlighters, and
  export and screen have to look the same. Only the stroke being written is drawn by GPUI directly, and it is added
  to the bitmap of the page once it is finished.
- **Pen pressure does not come from GPUI**, which only reports pens as mice on Windows and Linux.
  `vertex-app/src/pen.rs` reads the window messages (`WM_POINTER*`) before GPUI does. Other platforms need the same:
  `NSEvent` monitors on macOS, XInput2 on X11. Wayland offers no way around the toolkit, so it needs a change in GPUI.
- **PDF pages are drawn by `hayro`**, which is written in Rust. Should its fidelity not suffice, MuPDF is an
  alternative that the AGPL now permits.
- **Damaged documents are never overwritten.** `Loaded::safe_to_overwrite` is only true if nothing was lost while
  reading; otherwise "Save" asks for a new name.

## Status

Works: opening and saving all documents in `test/files`, all paper styles, PDF and image backgrounds, text, LaTeX
images, geometry (display only), pen with pressure (Windows), highlighter, stroke eraser, undo/redo, zoom.

Known gaps in what exists:

- Audio recordings inside of zip documents are not kept. Such documents count as damaged for the rule above.
- Pages are drawn on the UI thread as a whole. Large pages at high zoom need tiles and a background thread.
- Text uses the line height of `cosmic-text`, not of Pango, so long texts are slightly off.
- The shell was only tested on Windows, and pens only with injected input rather than real hardware.

## Roadmap

1. **Everyday writing:** tiles in the background, layers, page operations, selection, text editing, autosave
   and recovery, settings, touch gestures with palm rejection.
2. **Geometry:** port the shape tools onto `vertex-geometry`, including constraints and the 3D tools.
3. **PDF:** text selection, links, outline, export (`krilla` is a candidate for writing).
4. **Rest of the feature set:** audio (`cpal`), LaTeX, Lua plugins (`mlua`), translations, toolbars.
5. **Platforms:** pens on macOS, X11 and Wayland, installers, then removal of the C++ code.

## Checking against the C++ version

The C++ reader and writer served as reference: every test document was saved by C++ both directly and after a round
trip through Rust. The results are identical, except for the recording mentioned above.
