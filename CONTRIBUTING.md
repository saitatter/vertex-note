# Contributing to VertexNote

Thanks for helping to improve VertexNote.

## Before you start

- Check the existing [issues](https://github.com/saitatter/vertex-note/issues) and pull requests, and open an
  issue to discuss larger changes.
- Read [AGENTS.md](AGENTS.md). Its rules on architecture, user data and tests apply to people as well.
- New features belong into the [Rust port](docs/rust-port.md); the C++ application receives fixes.
- Bugs that also exist in [Xournal++](https://github.com/xournalpp/xournalpp) are best fixed there first.

## Development

The Rust port only needs a current stable [Rust](https://rustup.rs) toolchain:

```sh
cargo run -p vertex-app -- document.xopp
cargo test --workspace
```

For the C++ application, see [docs/windows-mingw64.md](docs/windows-mingw64.md) on Windows. On other systems,
the packages that CI installs are listed in [.github/actions](.github/actions).

## Pull requests

- Keep each pull request to one topic, made of small commits that build on their own.
- Use [Conventional Commits](https://www.conventionalcommits.org), as release notes are generated from them.
- Describe what changed, why, and how you tested it. Add screenshots for changes of the interface.
- Run the checks listed in [AGENTS.md](AGENTS.md#checks). CI runs them again.

## Licensing contributions

New code is accepted under AGPL-3.0-or-later. By contributing, you confirm that you have the right to submit your
work under this license. You keep your copyright; there is no copyright assignment. Name the source and license
of third-party code in the pull request, and see [docs/licensing.md](docs/licensing.md) for code from Xournal++.
