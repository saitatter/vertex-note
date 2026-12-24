# Working rules

- Follow the user's instructions over this file. Communicate concisely in Romanian when
  the user writes in Romanian; write code, documentation and commit messages in English.
- Use conventional commit titles and a body explaining what changed, why, and how it was
  checked. Keep each commit focused on one coherent change; split mixed work.
- `CHANGELOG.md` is generated from commit titles by the Release workflow. Do not edit it by
  hand; write titles that describe the effect for users.
- Do not bump versions, create tags, publish releases, rewrite history or force-push
  unless the user explicitly asks for it.
- Merge pull requests with several commits without squashing, so conventional commit
  intent reaches `main`; squash only single-change pull requests.
- Use plain text without emoji in documentation, release notes and UI copy.
- Keep current documentation in one living file per topic. Update it in the commit it
  describes, and remove superseded plans instead of adding dated notes.
- Do not invent behavior. Check it in code, tests or documentation, and report failures
  and limitations honestly.

## Project

VertexNote is a fork of Xournal++ for handwritten notes with precise, editable geometry.
Two implementations share the `.xopp` format:

- **C++20 and Qt 6** in `src`: the supported application.
- **Rust and GPUI** in `crates`: the port that will replace it. Read
  [docs/rust-port.md](docs/rust-port.md) for its decisions, gaps and roadmap.

Build new features in Rust. Change the C++ code for fixes and for what the user asks for.
[docs/vertex-note-architecture.md](docs/vertex-note-architecture.md) describes the geometry model.

## User data

- Never overwrite a document that was not read completely, and never replace a file before
  its successor is written. Losing notes is the worst bug this project can have.
- Every `.xopp` file must stay readable by Xournal++: geometry carries plain strokes as
  fallback, with the exact data in `vertexnote:*` attributes.
- A change of the file format needs the same support in C++ and Rust, and a test with a
  document in the old format.
- Work on copies of documents while testing. Never touch the user's notes or settings.

## Architecture

- Handwriting, highlighter, eraser, shape recognition and PDF annotation work on strokes.
  Precise geometry is a separate object type. Do not turn `Stroke` into a CAD object.
- Geometry objects, vertices, edges, faces and constraints have stable IDs.
- Every change of a document can be undone.
- C++: `src/core` is the document model and file format, `src/core/vertexnote` the
  geometry, `src/qt` the application. Documents are only changed through
  `QtDocumentController`, with `QtHistoryEntry` for undo. Commands are registered with
  `QtCommandHost::registerCommand()`, tool state lives in `QtToolState`.
- C++: do not block the event loop during pen input, and repaint the union of old and new
  bounds. Convert paths with `toStdWString()`, as `toStdString()` breaks diacritics on Windows.
- Rust: only `vertex-app` may depend on GPUI. All other crates stay free of UI code and are
  tested without a window. Plugins follow [docs/plugins.md](docs/plugins.md).
- Rust: `unsafe` is denied. Exceptions are limited to platform input (`pen.rs`, `stylus.rs`), and
  each block states why it is sound.

## Licensing

The project is AGPL-3.0-or-later, with parts inherited from Xournal++ under their original
license. Follow [docs/licensing.md](docs/licensing.md): new files are AGPL-3.0-or-later,
translations of Xournal++ code are GPL-3.0-or-later, and existing notices are never removed.

## Checks

Run what applies before pushing:

- Rust: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`
  and `cargo test --workspace --locked`.
- C++ on Windows: `scripts/mingw64-dev.ps1 test`, or `vertex-tests` for geometry only. It
  uses the UCRT64 environment of MSYS2, see [docs/windows-mingw64.md](docs/windows-mingw64.md).
- C++ elsewhere: configure with `-DENABLE_GTEST=ON`, build `test-units` and run it.
- `clang-format` on changed lines of C++ files only.

Add a test for every fixed bug, and check that it fails without the fix. Never weaken
assertions to obtain green CI.

## Token efficiency

- Search with `rg` before reading, read only relevant slices, and use `git diff` instead of
  re-reading files.
- Keep tool output short; never dump large files, logs or directories.
- Run focused tests first; broaden verification when changes or failures justify it.
- Preserve important findings across context compaction.
