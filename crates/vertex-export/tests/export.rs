// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use vertex_export::{pdf, png, svg};
use vertex_render::{Bitmap, Renderer, Target};
use vertex_xopp::{
    Background, Cap, Color, Document, Element, Image, Layer, Page, PaperStyle, PdfSource, Rect,
    Stroke, Text, Tool,
};

fn test_file(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/files")
        .join(name)
}

fn stroke(points: &[[f64; 2]]) -> Stroke {
    Stroke {
        tool: Tool::Pen,
        color: Color::hex(0xcc2200),
        width: 3.0,
        widths: vec![],
        points: points.to_vec(),
        fill: None,
        cap: Cap::Round,
        dashes: vec![],
        audio: None,
    }
}

fn everything() -> Document {
    let mut pressed = stroke(&[[20.0, 20.0], [60.0, 40.0], [100.0, 20.0], [140.0, 40.0]]);
    pressed.widths = vec![2.0, 2.0, 6.0];
    let mut dashed = stroke(&[[20.0, 60.0], [180.0, 60.0]]);
    dashed.dashes = vec![10.0, 8.0];
    let mut filled = stroke(&[[20.0, 80.0], [80.0, 80.0], [50.0, 120.0], [20.0, 80.0]]);
    filled.fill = Some(100);
    let mut marker = stroke(&[[20.0, 100.0], [180.0, 100.0]]);
    marker.tool = Tool::Highlighter;
    marker.color = Color::hex(0xffff00);
    marker.width = 14.0;
    let text = Text {
        text: "Notițe <&>\nși geometrie".into(),
        font: "Sans Bold".into(),
        size: 18.0,
        x: 20.0,
        y: 130.0,
        color: Color::hex(0x0044aa),
        audio: None,
    };
    let mut bitmap = Bitmap::new(8, 8).unwrap();
    bitmap.fill(tiny_skia::Color::from_rgba8(0, 120, 60, 255));
    let image = Image {
        rect: Rect {
            left: 120.0,
            top: 110.0,
            right: 170.0,
            bottom: 130.0,
        },
        data: bitmap.encode_png().unwrap(),
    };
    let strokes = [pressed, dashed, filled, marker];
    let mut elements: Vec<_> = strokes.map(Element::Stroke).into();
    elements.extend([Element::Text(text), Element::Image(image)]);
    let hidden = Layer {
        visible: false,
        elements: vec![Arc::new(Element::Stroke(stroke(&[
            [0.0, 0.0],
            [200.0, 200.0],
        ])))],
        ..Layer::default()
    };
    let page = Page {
        width: 200.0,
        height: 200.0,
        background: Background::Solid {
            color: Color::hex(0xfff8ee),
            style: PaperStyle::Graph,
            config: String::new(),
        },
        background_name: None,
        background_visible: true,
        layers: vec![
            Layer {
                elements: elements.into_iter().map(Arc::new).collect(),
                ..Layer::default()
            },
            hidden,
        ],
    };
    Document {
        pages: vec![page],
        ..Document::default()
    }
}

/// Shows pages of a PDF, like someone who opens the exported file.
fn with_background(data: Vec<u8>, page: &Page) -> Document {
    Document {
        pdf: Some(PdfSource {
            path: "exported.pdf".into(),
            attached: false,
            data: Some(Arc::new(data)),
        }),
        pages: vec![Page {
            background: Background::Pdf { page: 0 },
            layers: vec![Layer::default()],
            ..page.clone()
        }],
        ..Document::default()
    }
}

/// Mean difference of the channels, from 0 to 255.
fn difference(a: &Bitmap, b: &Bitmap) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let pairs = a.data().iter().zip(b.data());
    pairs.map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.data().len() as f64
}

/// The edges of letters are never the same, and there are more of them the more text and the thinner the font. So pages
/// full of text are compared with the smallest mistake that matters, which is being off by a pixel.
fn looks_like(expected: &Bitmap, actual: &Bitmap) -> Result<(), String> {
    let own = difference(expected, actual);
    if own < 3.0 {
        return Ok(());
    }
    let row = expected.width() as usize * 4;
    let shifted = [4, row].into_iter().flat_map(|offset| {
        let (a, b) = (expected.data(), actual.data());
        let end = a.len() - offset;
        [(&a[offset..], &b[..end]), (&a[..end], &b[offset..])]
    });
    let shifted = shifted.map(|(a, b)| {
        let pairs = a.iter().zip(b);
        pairs.map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64
    });
    let shifted = shifted.fold(f64::MAX, f64::min);
    if own < 0.6 * shifted {
        return Ok(());
    }
    Err(format!("{own}, and {shifted} if moved by a pixel"))
}

fn draw(document: &Document, page: usize) -> Bitmap {
    let page = &document.pages[page];
    Renderer::new(document).page(page, 2.0).unwrap()
}

#[test]
fn small_offsets_are_noticed() {
    let path = test_file("benchmark/typed-text.xopp");
    let document = vertex_xopp::load(&path).unwrap().document;
    let mut moved = document.clone();
    for element in &mut moved.pages[0].layers[0].elements {
        if let Element::Text(text) = Arc::make_mut(element) {
            text.x += 0.5;
        }
    }
    let (page, moved) = (draw(&document, 0), draw(&moved, 0));
    assert_eq!(looks_like(&page, &page), Ok(()));
    assert!(looks_like(&page, &moved).is_err());
}

#[test]
fn exported_pdfs_look_like_the_page() {
    let document = everything();
    let exported = pdf(&document, &[0]).unwrap();
    let shown = with_background(exported, &document.pages[0]);
    let (expected, actual) = (draw(&document, 0), draw(&shown, 0));
    let difference = difference(&expected, &actual);
    assert!(difference < 2.0, "{difference}");

    let content = Renderer::new(&shown).read(0, [200.0, 200.0]).unwrap();
    let text = content.text(0..content.characters.len());
    assert_eq!(text, "Notițe <&>\nși geometrie");
}

#[test]
fn annotated_pdfs_keep_their_text_links_and_outline() {
    let data = std::fs::read(test_file("pdf/links.pdf")).unwrap();
    let mut document = with_background(data, &Page::default());
    // The pages are exported in another order.
    let mut second = document.pages[0].clone();
    second.background = Background::Pdf { page: 1 };
    document.pages.push(second);
    let exported = pdf(&document, &[1, 0]).unwrap();

    let renderer = Renderer::with_pdf(Some(Arc::new(exported)));
    let links = renderer.read(1, [100.0, 100.0]).unwrap().links;
    let targets: Vec<_> = links.iter().map(|link| &link.target).collect();
    assert!(targets.contains(&&Target::Uri("https://example.org/".into())));
    assert!(
        targets
            .iter()
            .any(|t| matches!(t, Target::Page(0, y) if *y > 0.0))
    );
    let outline = renderer.outline();
    assert_eq!(outline.len(), 2);
    assert_eq!(outline[1].depth, 1);
    assert!(matches!(outline[0].target, Some(Target::Page(1, _))));
}

/// Returns whether the document could be read.
fn check(path: &Path) -> bool {
    let Ok(loaded) = vertex_xopp::load(path) else {
        return false;
    };
    let document = loaded.document;
    let pages: Vec<_> = (0..document.pages.len()).collect();
    let exported = pdf(&document, &pages).unwrap();
    for page in pages.iter().take(3) {
        let mut shown = with_background(exported.clone(), &document.pages[*page]);
        shown.pages[0].background = Background::Pdf { page: *page };
        let result = looks_like(&draw(&document, *page), &draw(&shown, 0));
        assert_eq!(result, Ok(()), "{} {page}", path.display());
        let svg = svg(&document, *page).unwrap();
        assert!(svg.starts_with("<?xml") && svg.ends_with("</svg>\n"));
    }
    true
}

#[test]
fn every_test_document_can_be_exported() {
    let mut documents = vec![];
    let mut paths = vec![test_file("")];
    while let Some(path) = paths.pop() {
        if path.is_dir() {
            let entries = std::fs::read_dir(path).unwrap();
            paths.extend(entries.map(|entry| entry.unwrap().path()));
        } else if path.extension().is_some_and(|e| e == "xopp" || e == "xoj") {
            documents.push(path);
        }
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let documents = std::iter::from_fn(|| documents.get(next.fetch_add(1, Relaxed)));
        documents.filter(|path| check(path)).count()
    };
    let count: usize = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .sum()
    });
    assert!(count > 20);
}

#[test]
fn svg_and_png_contain_the_page() {
    let document = everything();
    let drawing = svg(&document, 0).unwrap();
    assert!(drawing.contains("Notițe &lt;&amp;&gt;"));
    assert!(drawing.contains("stroke-dasharray=\"10 8\""));
    assert!(drawing.contains("mix-blend-mode:multiply"));
    assert!(drawing.contains("data:image/png;base64,"));
    // The hidden layer is left out.
    assert_eq!(drawing.matches("<g>").count(), 1);

    let image = Bitmap::decode_png(&png(&document, 0, 2.0).unwrap()).unwrap();
    assert_eq!((image.width(), image.height()), (400, 400));
    assert!(png(&document, 0, 1000.0).is_err());
    assert!(png(&document, 1, 1.0).is_err() && pdf(&document, &[1]).is_err());
}
