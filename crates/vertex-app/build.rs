// SPDX-License-Identifier: AGPL-3.0-or-later
//! Icon and version of the program, as Windows shows them.

fn main() {
    let part = |name: &str| std::env::var(format!("CARGO_PKG_VERSION{name}")).unwrap_or_default();
    let numbers = ["_MAJOR", "_MINOR", "_PATCH"].map(part).join(",");
    let macros = [
        format!("NUMBERS={numbers},0"),
        format!("VERSION=\"{}\"", part("")),
    ];
    println!("cargo:rerun-if-changed=../../packaging/windows/vertex-note.ico");
    embed_resource::compile("vertex-note.rc", macros)
        .manifest_optional()
        .expect("the resources could not be compiled");
}
