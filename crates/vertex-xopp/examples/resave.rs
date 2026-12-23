// SPDX-License-Identifier: GPL-3.0-or-later
//! Loads a document, reports problems and writes it again: `resave <input> <output>`.
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        return Err("usage: resave <input> <output>".into());
    };
    let start = Instant::now();
    let loaded = vertex_xopp::load(input.as_ref())?;
    let load_time = start.elapsed();
    let start = Instant::now();
    vertex_xopp::save(&loaded.document, output.as_ref())?;
    println!(
        "{} pages, load {load_time:.1?}, save {:.1?}",
        loaded.document.pages.len(),
        start.elapsed()
    );
    loaded
        .warnings
        .iter()
        .for_each(|warning| println!("warning: {warning}"));
    Ok(())
}
