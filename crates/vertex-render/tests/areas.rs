// SPDX-License-Identifier: AGPL-3.0-or-later
use std::path::Path;
use std::sync::Arc;

use vertex_render::{Area, Bitmap, Renderer, draw_stroke};
use vertex_xopp::{Color, Document, Element, Page, Stroke, Tool};

const TILE: u32 = 256;

fn open(name: &str) -> Document {
    let files = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test/files");
    vertex_xopp::load(&files.join(name)).unwrap().document
}

/// Splits a page into areas, some of which end at the edge of the page.
fn tiles(page: &Page, scale: f32) -> impl Iterator<Item = Area> {
    let whole = Area::page(page, scale);
    let rows = (0..whole.height).step_by(TILE as usize);
    rows.flat_map(move |top| {
        let columns = (0..whole.width).step_by(TILE as usize);
        columns.map(move |left| Area {
            left,
            top,
            width: TILE.min(whole.width - left),
            height: TILE.min(whole.height - top),
        })
    })
}

/// Largest difference between a part of a page and the same pixels of the whole page.
fn difference(whole: &Bitmap, part: &Bitmap, area: Area) -> u8 {
    let row = (area.width * 4) as usize;
    let rows = part.data().chunks(row).enumerate();
    let differences = rows.flat_map(|(y, pixels)| {
        let start = ((area.top as usize + y) * whole.width() as usize + area.left as usize) * 4;
        let expected = &whole.data()[start..start + row];
        pixels.iter().zip(expected).map(|(a, b)| a.abs_diff(*b))
    });
    differences.max().unwrap()
}

#[test]
fn parts_look_like_the_whole_page() {
    let names = [
        "packaged_xopp/suite.xopp",
        "packaged_xopp/text.xopp",
        "packaged_xopp/pdfBackground/old.xopp",
        "packaged_xopp/imgBackground/new.xopp",
        "load/image.xopp",
        "load/latex.xopp",
        "load/strokes.xopp",
        "benchmark/typed-text.xopp",
    ];
    for name in names {
        let document = open(name);
        let mut renderer = Renderer::new(&document);
        let page = Arc::new(document.pages[0].clone());
        for scale in [1.0, 2.7] {
            let whole = renderer.page(&page, scale).unwrap();
            for area in tiles(&page, scale) {
                let part = renderer.area(&page, area, scale).unwrap();
                let difference = difference(&whole, &part, area);
                // Coordinates relative to the area are rounded differently, which matters for single pixels.
                assert!(
                    difference <= 64,
                    "{name} at {scale}, {area:?}: {difference}"
                );
            }
        }
    }
}

/// Lines below one pixel used to be garbled where they enter an area.
#[test]
fn thin_lines_are_continued_in_the_next_part() {
    let mut page = Page::default();
    let line = |width, slope: f64| {
        let points = (0..60).map(|i| f64::from(i) * 10.0);
        Arc::new(Element::Stroke(Stroke {
            width,
            points: points.map(|x| [x, 100.0 + x * slope]).collect(),
            ..Stroke::default()
        }))
    };
    let widths = [0.4, 0.6, 0.9];
    let slopes = [0.05, 0.4, 0.9, 1.3];
    page.layers[0].elements = widths
        .iter()
        .flat_map(|width| slopes.iter().map(|slope| line(*width, *slope)))
        .collect();
    let page = Arc::new(page);
    let mut renderer = Renderer::new(&Document::default());
    let whole = renderer.page(&page, 1.0).unwrap();
    for area in tiles(&page, 1.0) {
        let part = renderer.area(&page, area, 1.0).unwrap();
        assert!(difference(&whole, &part, area) <= 32, "{area:?}");
    }
}

#[test]
fn strokes_can_be_added_to_parts() {
    let mut page = Page::default();
    let line = |tool, y| Stroke {
        tool,
        color: Color::hex(0x3060c0),
        width: 9.0,
        points: vec![[20.0, y], [300.0, y + 90.0], [560.0, y]],
        ..Stroke::default()
    };
    let mut renderer = Renderer::new(&Document::default());
    let empty = Arc::new(page.clone());
    let strokes = [line(Tool::Pen, 100.0), line(Tool::Highlighter, 130.0)];
    let elements = strokes.iter().cloned().map(Element::Stroke).map(Arc::new);
    page.layers[0].elements.extend(elements);
    let page = Arc::new(page);
    for area in tiles(&page, 1.5) {
        let mut added = renderer.area(&empty, area, 1.5).unwrap();
        for stroke in &strokes {
            draw_stroke(&mut added, stroke, area, 1.5);
        }
        let expected = renderer.area(&page, area, 1.5).unwrap();
        assert!(added.data() == expected.data(), "{area:?}");
    }
}

#[test]
fn an_edited_page_is_drawn_anew() {
    let mut page = Page::default();
    let mut renderer = Renderer::new(&Document::default());
    let area = Area::page(&page, 0.5);
    let draw = |renderer: &mut Renderer, page: &Page| {
        renderer.area(&Arc::new(page.clone()), area, 0.5).unwrap()
    };
    let empty = draw(&mut renderer, &page);
    let stroke = |x: f64| {
        Arc::new(Element::Stroke(Stroke {
            width: 20.0,
            points: vec![[x, 50.0], [x, 500.0]],
            ..Stroke::default()
        }))
    };
    page.layers[0].elements = vec![stroke(100.0), stroke(300.0)];
    let both = draw(&mut renderer, &page);
    page.layers[0].elements.remove(0);
    let one = draw(&mut renderer, &page);
    page.layers[0].elements.clear();
    assert!(both.data() != empty.data() && both.data() != one.data() && one.data() != empty.data());
    assert!(draw(&mut renderer, &page).data() == empty.data());
}

#[test]
fn enormous_pages_are_drawn_in_parts() {
    let page = Arc::new(Page {
        width: 100_000.0,
        height: 100_000.0,
        ..Page::default()
    });
    let mut renderer = Renderer::new(&Document::default());
    assert!(renderer.page(&page, 1.0).is_none());
    let area = Area {
        left: 99_000,
        top: 99_000,
        width: 256,
        height: 256,
    };
    assert!(renderer.area(&page, area, 1.0).is_some());
}
