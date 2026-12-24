// SPDX-License-Identifier: AGPL-3.0-or-later
//! Renders one page to a PNG: `render <document> <page> <scale> <output>`.
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [input, page, scale, output] = &args[..] else {
        return Err("usage: render <document> <page> <scale> <output>".into());
    };
    let loaded = vertex_xopp::load(input.as_ref())?;
    let page = loaded.document.pages.get(page.parse::<usize>()?);
    let page = page.ok_or("no such page")?;
    let mut renderer = vertex_render::Renderer::new(&loaded.document);
    let start = Instant::now();
    let bitmap = renderer
        .page(page, scale.parse()?)
        .ok_or("cannot draw at this scale")?;
    println!("rendered in {:.1?}", start.elapsed());
    bitmap.save_png(output)?;
    Ok(())
}
