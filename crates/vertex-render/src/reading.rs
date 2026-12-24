// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text, links, and outline of PDFs.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Rect as PdfRect, String as Bytes,
};
use hayro::hayro_syntax::page::Page as PdfPage;
use hayro::kurbo::{Affine, BezPath, Point};
use hayro_cmap::BfString;
use vertex_xopp::{Element, Page, Rect};

use crate::Renderer;

/// Height of a line above and below its base, in thousandths of the font size.
const ASCENT: f64 = 800.0;
const DESCENT: f64 = -200.0;
/// Limits for documents that refer to themselves.
const MAX_DEPTH: usize = 32;
const MAX_ENTRIES: usize = 10_000;

/// What separates a character from the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    None,
    Space,
    Line,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Character {
    /// More than one for ligatures.
    pub text: String,
    pub rect: Rect,
    pub gap: Gap,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Zero-based page of the PDF, and the place on it, from 0 at the top to 1 at the bottom.
    Page(usize, f64),
    Uri(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub rect: Rect,
    pub target: Target,
}

/// Entry of a table of contents.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub depth: usize,
    pub target: Option<Target>,
}

/// What can be read on a page. Positions are in units of the page it is the background of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub characters: Vec<Character>,
    pub links: Vec<Link>,
}

fn distance(rect: &Rect, [x, y]: [f64; 2]) -> f64 {
    let outside = |from: f64, to: f64, at: f64| (from - at).max(at - to).max(0.0);
    // Being on the same line counts more than being close.
    outside(rect.left, rect.right, x) + 4.0 * outside(rect.top, rect.bottom, y)
}

impl Content {
    fn nearest(&self, point: [f64; 2]) -> Option<usize> {
        let indices = 0..self.characters.len();
        indices.min_by(|a, b| {
            let distance = |index: usize| distance(&self.characters[index].rect, point);
            distance(*a).total_cmp(&distance(*b))
        })
    }

    pub fn is_text_at(&self, point: [f64; 2]) -> bool {
        let mut characters = self.characters.iter();
        characters.any(|character| distance(&character.rect, point) == 0.0)
    }

    pub fn link_at(&self, [x, y]: [f64; 2]) -> Option<&Link> {
        let mut links = self.links.iter();
        links.find(|Link { rect, .. }| {
            (rect.left..=rect.right).contains(&x) && (rect.top..=rect.bottom).contains(&y)
        })
    }

    /// The characters from one point to another.
    pub fn between(&self, from: [f64; 2], to: [f64; 2]) -> std::ops::Range<usize> {
        match (self.nearest(from), self.nearest(to)) {
            (Some(from), Some(to)) => from.min(to)..from.max(to) + 1,
            _ => 0..0,
        }
    }

    /// The word at a point.
    pub fn word_at(&self, point: [f64; 2]) -> std::ops::Range<usize> {
        let Some(at) = self.nearest(point) else {
            return 0..0;
        };
        let characters = &self.characters;
        let start = (0..=at).rev().find(|i| characters[*i].gap != Gap::None);
        let end = (at + 1..characters.len()).find(|i| characters[*i].gap != Gap::None);
        start.unwrap_or(0)..end.unwrap_or(characters.len())
    }

    pub fn text(&self, range: std::ops::Range<usize>) -> String {
        let mut text = String::new();
        for character in self.characters.get(range).unwrap_or_default() {
            match character.gap {
                _ if text.is_empty() => {}
                Gap::None => {}
                Gap::Space => text.push(' '),
                Gap::Line => text.push('\n'),
            }
            text.push_str(&character.text);
        }
        text
    }

    /// One area per line.
    pub fn areas(&self, range: std::ops::Range<usize>) -> Vec<Rect> {
        let mut areas: Vec<Rect> = vec![];
        for character in self.characters.get(range).unwrap_or_default() {
            let rect = character.rect;
            match areas.last_mut() {
                Some(area) if character.gap != Gap::Line => {
                    area.left = area.left.min(rect.left);
                    area.top = area.top.min(rect.top);
                    area.right = area.right.max(rect.right);
                    area.bottom = area.bottom.max(rect.bottom);
                }
                _ => areas.push(rect),
            }
        }
        areas
    }

    /// Areas of everything that matches, regardless of case and line breaks.
    pub fn find(&self, query: &str) -> Vec<Vec<Rect>> {
        // Every letter of the text, and the character it belongs to.
        let mut letters: Vec<(char, usize)> = vec![];
        for (index, character) in self.characters.iter().enumerate() {
            if character.gap != Gap::None && index > 0 {
                letters.push((' ', index));
            }
            let folded = fold(&character.text);
            letters.extend(folded.chars().map(|letter| (letter, index)));
        }
        let query: Vec<char> = fold(query.trim()).chars().collect();
        let mut found = vec![];
        let mut start = 0;
        while !query.is_empty() && start + query.len() <= letters.len() {
            let candidate = &letters[start..start + query.len()];
            if candidate.iter().map(|(letter, _)| letter).eq(&query) {
                let last = candidate[query.len() - 1].1;
                found.push(self.areas(candidate[0].1..last + 1));
                start += query.len();
            } else {
                start += 1;
            }
        }
        found
    }
}

/// Makes texts comparable: lower case, simple spaces, and no ligatures.
fn fold(text: &str) -> String {
    let mut folded = String::new();
    let mut space = false;
    for letter in text.chars() {
        if letter.is_whitespace() {
            if !space {
                folded.push(' ');
            }
            space = true;
            continue;
        }
        space = false;
        match letter {
            '\u{ad}' => {}
            '\u{fb00}' => folded.push_str("ff"),
            '\u{fb01}' => folded.push_str("fi"),
            '\u{fb02}' => folded.push_str("fl"),
            '\u{fb03}' => folded.push_str("ffi"),
            '\u{fb04}' => folded.push_str("ffl"),
            _ => folded.extend(letter.to_lowercase()),
        }
    }
    folded
}

/// Collects glyphs instead of drawing them.
struct Reader {
    characters: Vec<Character>,
    /// End of the last glyph on its base line, the direction of the line, and the font size.
    last: Option<(Point, Point, f64)>,
}

impl Reader {
    fn glyph(&mut self, glyph: &Glyph<'_>, transform: Affine) {
        let Some(text) = glyph.as_unicode() else {
            return;
        };
        let text = match text {
            BfString::Char(letter) => letter.to_string(),
            BfString::String(text) => text,
        };
        let width = match glyph {
            Glyph::Outline(glyph) => glyph.advance_width().map(f64::from),
            Glyph::Type3(glyph) => glyph.advance_width().map(f64::from),
        };
        let width = width.unwrap_or(500.0);
        let start = transform * Point::ZERO;
        let end = transform * Point::new(width, 0.0);
        let up = transform * Point::new(0.0, 1000.0) - start;
        let along = transform * Point::new(1000.0, 0.0) - start;
        let size = up.hypot();
        if !(size > 0.0 && size.is_finite() && along.hypot() > 0.0) {
            return;
        }
        let blank = text.chars().all(char::is_whitespace);
        let gap = match self.last {
            None => Gap::None,
            Some((last, direction, last_size)) => {
                let offset = start - last;
                let direction = direction.to_vec2();
                let (forward, aside) = (offset.dot(direction), offset.cross(direction).abs());
                let size = size.max(last_size);
                if aside > 0.6 * size || forward < -1.5 * size {
                    Gap::Line
                } else if forward > 0.15 * size {
                    Gap::Space
                } else {
                    Gap::None
                }
            }
        };
        let direction = (along / along.hypot()).to_point();
        if blank {
            // Moves the end back a bit, so that the next glyph counts as separate.
            let before = end - along / along.hypot() * size * 0.2;
            if gap != Gap::Line {
                self.last = Some((before, direction, size));
            }
            return;
        }
        self.last = Some((end, direction, size));
        let corners = [
            (0.0, ASCENT),
            (width, ASCENT),
            (0.0, DESCENT),
            (width, DESCENT),
        ];
        let corners = corners.map(|(x, y)| transform * Point::new(x, y));
        let range = |value: fn(&Point) -> f64| {
            let values = corners.iter().map(value);
            let min = values.clone().fold(f64::INFINITY, f64::min);
            (min, values.fold(f64::NEG_INFINITY, f64::max))
        };
        let ((left, right), (top, bottom)) = (range(|p| p.x), range(|p| p.y));
        self.characters.push(Character {
            text,
            rect: Rect {
                left,
                top,
                right,
                bottom,
            },
            gap,
        });
    }
}

impl<'a> Device<'a> for Reader {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        // Outlined letters are drawn twice.
        if matches!(mode, DrawMode::Stroke(_)) {
            return;
        }
        for glyph in run.glyphs() {
            self.glyph(glyph, props.transform * glyph.transform());
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// PDFs write text as UTF-16, UTF-8, or something close to Latin-1.
fn decode(bytes: &[u8]) -> String {
    match bytes {
        [0xfe, 0xff, rest @ ..] => {
            let units = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_be_bytes(*b));
            let letters = char::decode_utf16(units);
            letters
                .map(|l| l.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => bytes.iter().copied().map(char::from).collect(),
    }
}

/// Finds out where links lead to.
struct Destinations<'a> {
    pages: HashMap<ObjectIdentifier, usize>,
    pdf: &'a Pdf,
    catalog: Dict<'a>,
}

impl<'a> Destinations<'a> {
    fn new(pdf: &'a Pdf) -> Option<Self> {
        let ids = pdf.pages().iter().enumerate();
        let ids = ids.filter_map(|(index, page)| Some((page.raw().obj_id()?, index)));
        Some(Self {
            pages: ids.collect(),
            pdf,
            catalog: pdf.xref().get(pdf.xref().root_id())?,
        })
    }

    /// Of a link or an entry of the outline.
    fn target(&self, dict: &Dict<'a>) -> Option<Target> {
        if let Some(destination) = dict.get::<Object<'a>>("Dest") {
            return self.destination(destination, 0);
        }
        let action: Dict<'a> = dict.get("A")?;
        let kind: Name<'a> = action.get("S")?;
        match kind.as_str() {
            "GoTo" => self.destination(action.get("D")?, 0),
            "URI" => {
                let uri: Bytes<'a> = action.get("URI")?;
                Some(Target::Uri(decode(uri.as_bytes())))
            }
            _ => None,
        }
    }

    fn destination(&self, destination: Object<'a>, depth: usize) -> Option<Target> {
        if depth > MAX_DEPTH {
            return None;
        }
        match destination {
            Object::Array(array) => self.place(&array),
            Object::Dict(dict) => self.destination(dict.get("D")?, depth + 1),
            Object::Name(name) => {
                let named: Dict<'a> = self.catalog.get("Dests")?;
                self.destination(named.get(name.as_str())?, depth + 1)
            }
            Object::String(name) => {
                let names: Dict<'a> = self.catalog.get("Names")?;
                let found = find_name(&names.get("Dests")?, name.as_bytes(), 0)?;
                self.destination(found, depth + 1)
            }
            _ => None,
        }
    }

    fn place(&self, array: &Array<'a>) -> Option<Target> {
        let page = match array.raw_iter().next()? {
            MaybeRef::Ref(reference) => *self.pages.get(&reference.into())?,
            // Some programs write the number instead.
            MaybeRef::NotRef(number) => usize::try_from(number.into_i32()?).ok()?,
        };
        let parts: Vec<Object<'a>> = array.iter::<Object<'a>>().skip(1).collect();
        let number = |index: usize| parts.get(index).cloned().and_then(Object::into_f32);
        let kind = parts.first().cloned().and_then(Object::into_name);
        let top = match kind.as_ref().map(Name::as_str) {
            Some("XYZ") => number(2),
            Some("FitH" | "FitBH") => number(1),
            Some("FitR") => number(4),
            _ => None,
        };
        let page_of_pdf = self.pdf.pages().get(page)?;
        let y = top.map_or(0.0, |top| {
            let transform = page_of_pdf.initial_transform(true).to_kurbo();
            let y = (transform * Point::new(0.0, f64::from(top))).y;
            (y / f64::from(page_of_pdf.render_dimensions().1)).clamp(0.0, 1.0)
        });
        Some(Target::Page(page, y))
    }
}

/// Searches a name tree.
fn find_name<'a>(tree: &Dict<'a>, name: &[u8], depth: usize) -> Option<Object<'a>> {
    if depth > MAX_DEPTH {
        return None;
    }
    if let Some(names) = tree.get::<Array<'a>>("Names") {
        let mut entries = names.iter::<Object<'a>>();
        while let (Some(key), Some(value)) = (entries.next(), entries.next()) {
            if key.into_string().is_some_and(|key| key.as_bytes() == name) {
                return Some(value);
            }
        }
    }
    let kids: Array<'a> = tree.get("Kids")?;
    kids.iter::<Dict<'a>>().find_map(|kid| {
        if let Some(limits) = kid.get::<Array<'a>>("Limits") {
            let mut limits = limits.iter::<Bytes<'a>>();
            if let (Some(from), Some(to)) = (limits.next(), limits.next())
                && !(from.as_bytes()..=to.as_bytes()).contains(&name)
            {
                return None;
            }
        }
        find_name(&kid, name, depth + 1)
    })
}

fn read_links(page: &PdfPage<'_>, destinations: &Destinations<'_>, transform: Affine) -> Vec<Link> {
    // Comes from the same PDF, but borrows it through another object.
    let Some(page) = destinations.pdf.pages().get(
        page.raw()
            .obj_id()
            .and_then(|id| destinations.pages.get(&id).copied())
            .unwrap_or(usize::MAX),
    ) else {
        return vec![];
    };
    let Some(annotations) = page.raw().get::<Array<'_>>("Annots") else {
        return vec![];
    };
    let links = annotations.iter::<Dict<'_>>().filter_map(|annotation| {
        let kind: Name<'_> = annotation.get("Subtype")?;
        if kind.as_str() != "Link" {
            return None;
        }
        let rect: PdfRect = annotation.get("Rect")?;
        let rect = hayro::kurbo::Rect::new(rect.x0, rect.y0, rect.x1, rect.y1);
        let rect = transform.transform_rect_bbox(rect.abs());
        Some(Link {
            rect: Rect {
                left: rect.x0,
                top: rect.y0,
                right: rect.x1,
                bottom: rect.y1,
            },
            target: destinations.target(&annotation)?,
        })
    });
    links.collect()
}

fn read_outline(pdf: &Pdf) -> Option<Vec<Entry>> {
    let destinations = Destinations::new(pdf)?;
    let outlines: Dict<'_> = destinations.catalog.get("Outlines")?;
    let mut entries = vec![];
    // The next entry of every level.
    let mut levels: Vec<Option<Dict<'_>>> = vec![outlines.get("First")];
    while let Some(level) = levels.last_mut() {
        let Some(item) = level.take() else {
            levels.pop();
            continue;
        };
        *level = item.get("Next");
        let depth = levels.len() - 1;
        let title = item.get::<Bytes<'_>>("Title");
        entries.push(Entry {
            title: title.map_or_else(String::new, |title| decode(title.as_bytes())),
            depth,
            target: destinations.target(&item),
        });
        if entries.len() >= MAX_ENTRIES {
            break;
        }
        if depth < MAX_DEPTH {
            levels.push(item.get("First"));
        }
    }
    Some(entries)
}

impl Renderer {
    /// Reads a page of the PDF that is stretched to `width` x `height`.
    pub fn read(&self, index: usize, [width, height]: [f64; 2]) -> Option<Content> {
        let pdf = self.pdf.as_ref()?;
        let page = pdf.pages().get(index)?;
        let (from_width, from_height) = page.render_dimensions();
        let transform = Affine::scale_non_uniform(
            width / f64::from(from_width),
            height / f64::from(from_height),
        ) * page.initial_transform(true).to_kurbo();
        let read = || {
            let mut reader = Reader {
                characters: vec![],
                last: None,
            };
            let cache = InterpreterCache::new();
            let whole = hayro::kurbo::Rect::new(0.0, 0.0, width, height);
            let settings = InterpreterSettings::default();
            let mut context = Context::new(transform, whole, &cache, page.xref(), settings);
            interpret_page(page, &mut context, &mut reader);
            reader.characters
        };
        let links = || {
            let destinations = Destinations::new(pdf)?;
            Some(read_links(page, &destinations, transform))
        };
        Some(Content {
            characters: catch_unwind(AssertUnwindSafe(read)).unwrap_or_default(),
            links: catch_unwind(AssertUnwindSafe(links))
                .ok()
                .flatten()
                .unwrap_or_default(),
        })
    }

    pub fn outline(&self) -> Vec<Entry> {
        let read = || self.pdf.as_ref().and_then(read_outline);
        let entries = catch_unwind(AssertUnwindSafe(read));
        entries.ok().flatten().unwrap_or_default()
    }

    /// Areas on a page that contain a text, both in its elements and in the PDF behind it.
    pub fn find(&mut self, page: &Page, query: &str) -> Vec<Vec<Rect>> {
        let mut found = vec![];
        if let vertex_xopp::Background::Pdf { page: index } = page.background
            && let Some(content) = self.read(index, [page.width, page.height])
        {
            found = content.find(query);
        }
        let query = fold(query.trim());
        if query.is_empty() {
            return vec![];
        }
        for element in crate::elements(page) {
            match &**element {
                Element::Text(text) if fold(&text.text).contains(&query) => {
                    let renderer = self.text.get_or_insert_default();
                    found.push(vec![renderer.frame(text)]);
                }
                Element::Tex(tex) if fold(&tex.source).contains(&query) => {
                    found.push(vec![tex.rect]);
                }
                _ => {}
            }
        }
        found.sort_by(|a, b| a[0].top.total_cmp(&b[0].top));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const PAGE: [f64; 2] = [200.0, 200.0];

    fn renderer(name: &str) -> Renderer {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test/files/pdf/");
        let data = std::fs::read(format!("{path}{name}")).unwrap();
        Renderer::with_pdf(Some(Arc::new(data)))
    }

    /// A page with text, without the table that says where the objects are, as readers can do without.
    fn with_text(operations: &str) -> Renderer {
        let length = operations.len();
        let pdf = format!(
            "%PDF-1.4
1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj
2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>> endobj
4 0 obj <</Length {length}>> stream
{operations}
endstream endobj
5 0 obj <</Type/Font/Subtype/Type1/BaseFont/Helvetica>> endobj
trailer <</Root 1 0 R/Size 6>>
%%EOF"
        );
        Renderer::with_pdf(Some(Arc::new(pdf.into_bytes())))
    }

    #[test]
    fn text_can_be_selected_and_found() {
        let lines = "BT /F 10 Tf 20 150 Td (Hello big) Tj 0 -12 Td [(W) 50 (orld)] TJ ET";
        let mut renderer = with_text(lines);
        let content = renderer.read(0, PAGE).unwrap();
        assert_eq!(
            content.text(0..content.characters.len()),
            "Hello big\nWorld"
        );

        let first = content.characters[0].rect;
        assert!((first.left - 20.0).abs() < 0.5 && first.top < 50.0 && first.bottom > 50.0);
        assert!(content.is_text_at([22.0, 48.0]) && !content.is_text_at([150.0, 48.0]));
        assert_eq!(content.text(content.word_at([22.0, 48.0])), "Hello");
        // From the middle of the first line to the start of the second one.
        let range = content.between([48.0, 48.0], [21.0, 60.0]);
        assert_eq!(content.text(range.clone()), "big\nW");
        assert_eq!(content.areas(range).len(), 2);

        assert_eq!(content.find("BIG world").len(), 1);
        assert_eq!(content.find("l").len(), 3);
        assert!(content.find("missing").is_empty() && content.find(" ").is_empty());

        let page = Page {
            width: 200.0,
            height: 200.0,
            background: vertex_xopp::Background::Pdf { page: 0 },
            ..Page::default()
        };
        assert_eq!(renderer.find(&page, "world").len(), 1);
    }

    #[test]
    fn invisible_text_of_scans_is_read() {
        let renderer = with_text("BT /F 10 Tf 3 Tr 20 150 Td (Scan) Tj ET");
        let content = renderer.read(0, PAGE).unwrap();
        assert_eq!(content.text(0..content.characters.len()), "Scan");
    }

    #[test]
    fn links_and_outline_lead_somewhere() {
        let renderer = renderer("links.pdf");
        let links = renderer.read(0, [300.0, 300.0]).unwrap().links;
        assert_eq!(links[0].target, Target::Uri("https://example.org/".into()));
        assert!(matches!(links[1].target, Target::Page(1, y) if y > 0.0 && y < 1.0));
        let outline = renderer.outline();
        let titles: Vec<_> = outline
            .iter()
            .map(|e| (e.title.as_str(), e.depth))
            .collect();
        assert_eq!(titles, [("Notițe \u{1f600}", 0), ("Child", 1)]);
        assert!(matches!(outline[1].target, Some(Target::Page(1, _))));
        // A PDF that cannot be read has neither.
        assert!(Renderer::with_pdf(None).outline().is_empty());
    }
}
