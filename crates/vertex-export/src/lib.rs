// SPDX-License-Identifier: AGPL-3.0-or-later
//! Writes pages in formats that other programs can read.

mod pdf;
mod svg;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use thiserror::Error;
use vertex_render::Renderer;
use vertex_xopp::{Background, Document, Layer, Page};

pub use pdf::pdf;
pub use svg::svg;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("page {0} does not exist")]
    MissingPage(usize),
    #[error("a page is too large")]
    TooLarge,
    #[error("the PDF cannot be written: {0}")]
    Pdf(String),
}

/// Understands lists such as `1-3, 7`. Without any number, all pages are meant.
pub fn parse_pages(text: &str, count: usize) -> Option<Vec<usize>> {
    let mut pages = vec![];
    for part in text.split([',', ';']).map(str::trim) {
        if part.is_empty() {
            continue;
        }
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let number = |text: &str| text.trim().parse::<usize>().ok();
        let (from, to) = (number(from)?, number(to)?);
        if from == 0 || to < from || to > count {
            return None;
        }
        pages.extend(from - 1..to);
    }
    if pages.is_empty() {
        pages.extend(0..count);
    }
    Some(pages)
}

/// A page as bitmap. `scale` is the number of pixels per page unit, which is 1/72 inch.
pub fn png(document: &Document, page: usize, scale: f32) -> Result<Vec<u8>, ExportError> {
    let page = document
        .pages
        .get(page)
        .ok_or(ExportError::MissingPage(page + 1))?;
    let bitmap = Renderer::new(document).page(page, scale);
    let png = bitmap.and_then(|bitmap| bitmap.encode_png().ok());
    png.ok_or(ExportError::TooLarge)
}

/// The background of a page as bitmap, for formats that cannot contain it otherwise.
fn background_png(renderer: &mut Renderer, page: &Page, scale: f32) -> Option<Vec<u8>> {
    let page = Page {
        layers: vec![Layer::default()],
        ..page.clone()
    };
    renderer.page(&page, scale)?.encode_png().ok()
}

/// Libraries for PDFs may give up in unpleasant ways.
fn guarded<T>(task: impl FnOnce() -> Option<T>) -> Option<T> {
    catch_unwind(AssertUnwindSafe(task)).ok().flatten()
}

fn image_of(page: &Page) -> Option<&Arc<Vec<u8>>> {
    match &page.background {
        Background::Image(image) => image.data.as_ref(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_pages() {
        assert_eq!(parse_pages("1-3, 5", 5), Some(vec![0, 1, 2, 4]));
        assert_eq!(parse_pages(" ", 2), Some(vec![0, 1]));
        assert_eq!(parse_pages("3 - 3", 3), Some(vec![2]));
        for wrong in ["0", "4", "2-1", "a", "1-", "-"] {
            assert_eq!(parse_pages(wrong, 3), None, "{wrong}");
        }
    }
}
