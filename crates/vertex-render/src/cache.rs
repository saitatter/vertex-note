// SPDX-License-Identifier: AGPL-3.0-or-later
use std::sync::Arc;

use tiny_skia::Pixmap;
use vertex_xopp::Element;

use crate::Area;

/// Enough for a handful of large photos, or a page of a PDF on a large screen.
const MAX_BYTES: usize = 128 << 20;

/// What a bitmap was made from. Holding the data ensures that its address is not used for something else.
pub enum Source {
    /// With the width in pixels, or 0 if the size of the bitmap is fixed.
    Element(Arc<Element>, u32),
    Background(Arc<Vec<u8>>),
    /// Page, part of it, size of the page in the document, and scale.
    Pdf(usize, Area, [f64; 2], f32),
}

impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Element(a, width), Self::Element(b, other)) => {
                Arc::ptr_eq(a, b) && width == other
            }
            (Self::Background(a), Self::Background(b)) => Arc::ptr_eq(a, b),
            (Self::Pdf(a, b, c, d), Self::Pdf(e, f, g, h)) => (a, b, c, d) == (e, f, g, h),
            _ => false,
        }
    }
}

/// The least recently used bitmaps come first. Failures are remembered as well.
#[derive(Default)]
pub struct Cache(Vec<(Source, Option<Pixmap>)>);

impl Cache {
    pub fn get(
        &mut self,
        source: Source,
        create: impl FnOnce() -> Option<Pixmap>,
    ) -> Option<&Pixmap> {
        let known = self.0.iter().position(|(known, _)| *known == source);
        let entry = match known {
            Some(index) => self.0.remove(index),
            None => (source, create()),
        };
        self.0.push(entry);
        let size = |bitmap: &Option<Pixmap>| bitmap.as_ref().map_or(0, |b| b.data().len());
        let mut total: usize = self.0.iter().map(|(_, bitmap)| size(bitmap)).sum();
        let mut unused = 0;
        while total > MAX_BYTES && unused + 1 < self.0.len() {
            total -= size(&self.0[unused].1);
            unused += 1;
        }
        self.0.drain(..unused);
        self.0.last()?.1.as_ref()
    }
}
