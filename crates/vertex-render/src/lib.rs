// SPDX-License-Identifier: AGPL-3.0-or-later
//! Draws document pages into bitmaps, on the CPU and without any UI toolkit.

mod cache;
pub mod paper;
mod reading;
mod text;

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use cache::{Cache, Source};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Affine;
use hayro::{RenderCache, RenderSettings, vello_cpu};
use tiny_skia::{
    BlendMode, FillRule, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint,
    StrokeDash, Transform,
};
use vertex_xopp::{Background, Cap, Color, Document, Element, Geometry, Page, Rect, Stroke, Tool};

/// Opacity of highlighter strokes.
pub const HIGHLIGHTER_ALPHA: u8 = 120;
/// In pixels. Anything thinner has gaps.
const MIN_SEGMENT_WIDTH: f32 = 0.3;
const CONSTRUCTION_DASHES: [f32; 2] = [4.0, 3.0];
/// Bitmaps above this size are a sign of a broken document rather than of a large page.
const MAX_SIDE: u32 = 16384;
/// Background PDFs are drawn in squares of this size, as interpreting them again for every small area is slow.
const PDF_BLOCK: u32 = 2048;
/// Formulas are scaled up beyond this width.
const MAX_TEX_WIDTH: f64 = 4096.0;

pub use reading::{Character, Content, Entry, Gap, Link, Target};
pub use text::{Face, Font, FontId, Glyph, Run, TextRenderer, font};
/// Premultiplied RGBA bitmap.
pub use tiny_skia::Pixmap as Bitmap;

/// Part of a page, in pixels at the scale it is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    pub fn page(page: &Page, scale: f32) -> Self {
        let side = |length: f64| (length * f64::from(scale)).ceil().max(1.0) as u32;
        Self {
            left: 0,
            top: 0,
            width: side(page.width),
            height: side(page.height),
        }
    }

    /// Whether something with these bounds (in page units) is visible.
    pub fn intersects(&self, bounds: &Rect, scale: f32) -> bool {
        let scale = f64::from(scale);
        let overlap = |from: f64, to: f64, start: u32, length: u32| {
            let (start, length) = (f64::from(start), f64::from(length));
            to * scale >= start && from * scale <= start + length
        };
        overlap(bounds.left, bounds.right, self.left, self.width)
            && overlap(bounds.top, bounds.bottom, self.top, self.height)
    }
}

/// Maps page units to the pixels of a bitmap that starts at `left`, `top` on the scaled page.
#[derive(Clone, Copy)]
struct View {
    scale: f32,
    left: u32,
    top: u32,
}

impl View {
    fn new(area: Area, scale: f32) -> Self {
        Self {
            scale,
            left: area.left,
            top: area.top,
        }
    }

    fn transform(self) -> Transform {
        let (left, top) = (self.left as f32, self.top as f32);
        Transform::from_row(self.scale, 0.0, 0.0, self.scale, -left, -top)
    }
}

/// A page with the bounds of its elements, in the order of drawing.
struct Indexed {
    page: Arc<Page>,
    bounds: Vec<Rect>,
}

/// Draws the pages of one document. Caches fonts, decoded images, and the background PDF.
pub struct Renderer {
    /// Created when needed, as looking for fonts takes a while.
    text: Option<text::TextRenderer>,
    pdf: Option<Pdf>,
    indexed: Option<Indexed>,
    cache: Cache,
}

fn elements(page: &Page) -> impl Iterator<Item = &Arc<Element>> {
    let visible = page.layers.iter().filter(|layer| layer.visible);
    visible.flat_map(|layer| &layer.elements)
}

impl Renderer {
    /// Only the PDF is taken from the document. Pages are passed on drawing, as they may have changed by then.
    pub fn new(document: &Document) -> Self {
        Self::with_pdf(document.pdf.as_ref().and_then(|pdf| pdf.data.clone()))
    }

    pub fn with_pdf(data: Option<Arc<Vec<u8>>>) -> Self {
        Self {
            text: None,
            pdf: data.and_then(|data| Pdf::new(data).ok()),
            indexed: None,
            cache: Cache::default(),
        }
    }

    /// Draws a page at `scale` pixels per point. Returns `None` for unusable sizes.
    pub fn page(&mut self, page: &Page, scale: f32) -> Option<Pixmap> {
        self.area(&Arc::new(page.clone()), Area::page(page, scale), scale)
    }

    /// Draws a part of a page. Passing the same page again is faster than an equal one.
    pub fn area(&mut self, page: &Arc<Page>, area: Area, scale: f32) -> Option<Pixmap> {
        if area.width.max(area.height) > MAX_SIDE {
            return None;
        }
        let mut target = Pixmap::new(area.width, area.height)?;
        let view = View::new(area, scale);
        self.background(&mut target, page, area, scale);
        let indexed = self.index(page);
        for (element, bounds) in elements(page).zip(&indexed.bounds) {
            if !area.intersects(bounds, scale) {
                continue;
            }
            self.element(&mut target, element, view);
        }
        self.indexed = Some(indexed);
        Some(target)
    }

    fn element(&mut self, target: &mut Pixmap, element: &Arc<Element>, view: View) {
        match &**element {
            Element::Stroke(stroke) => stroke_onto(target, stroke, view),
            Element::Geometry(geometry) => {
                let strokes = geometry_strokes(geometry);
                strokes.iter().for_each(|s| stroke_onto(target, s, view));
            }
            Element::Text(text) => {
                let renderer = self.text.get_or_insert_with(text::TextRenderer::new);
                renderer.draw(target, text, view);
            }
            Element::Image(image) => {
                let source = Source::Element(element.clone(), 0);
                if let Some(bitmap) = self.cache.get(source, || decode(&image.data)) {
                    place(target, bitmap, &image.rect, view);
                }
            }
            Element::Tex(tex) => {
                let width = (tex.rect.right - tex.rect.left) * f64::from(view.scale);
                let width = width.ceil().clamp(1.0, MAX_TEX_WIDTH) as u32;
                let source = Source::Element(element.clone(), width);
                let draw = || match Pdf::new(tex.data.clone()) {
                    Ok(pdf) => formula(&pdf, width),
                    _ => decode(&tex.data),
                };
                if let Some(bitmap) = self.cache.get(source, draw) {
                    place(target, bitmap, &tex.rect, view);
                }
            }
        }
    }

    /// Draws elements on nothing, from the origin up to a size in page units.
    pub fn elements(
        &mut self,
        elements: &[Arc<Element>],
        size: [f64; 2],
        scale: f32,
    ) -> Option<Pixmap> {
        let [width, height] = size.map(|length| (length * f64::from(scale)).ceil().max(1.0));
        if width.max(height) > f64::from(MAX_SIDE) {
            return None;
        }
        let area = Area {
            left: 0,
            top: 0,
            width: width as u32,
            height: height as u32,
        };
        let mut target = Pixmap::new(area.width, area.height)?;
        for element in elements {
            self.element(&mut target, element, View::new(area, scale));
        }
        Some(target)
    }

    /// Reuses what is known about elements that were on the page before.
    fn index(&mut self, page: &Arc<Page>) -> Indexed {
        let previous = self.indexed.take();
        if let Some(indexed) = previous.as_ref()
            && Arc::ptr_eq(&indexed.page, page)
        {
            return previous.unwrap();
        }
        let known: HashMap<*const Element, Rect> = previous
            .iter()
            .flat_map(|old| {
                elements(&old.page)
                    .map(Arc::as_ptr)
                    .zip(old.bounds.iter().copied())
            })
            .collect();
        let bounds = elements(page).map(|element| {
            let known = known.get(&Arc::as_ptr(element)).copied();
            known.unwrap_or_else(|| {
                bounds(element).unwrap_or_else(|text| {
                    let renderer = self.text.get_or_insert_with(text::TextRenderer::new);
                    renderer.bounds(text)
                })
            })
        });
        Indexed {
            page: page.clone(),
            bounds: bounds.collect(),
        }
    }

    fn background(&mut self, target: &mut Pixmap, page: &Page, area: Area, scale: f32) {
        let view = View::new(area, scale);
        target.fill(tiny_skia::Color::WHITE);
        if !page.background_visible {
            return;
        }
        match &page.background {
            Background::Solid { color, style, .. } => {
                target.fill(tiny_skia::Color::from_rgba8(color.r, color.g, color.b, 255));
                let (width, height) = (page.width as f32, page.height as f32);
                paper::draw(target, *style, *color, width, height, view);
            }
            Background::Pdf { page: index } => {
                let whole = Area::page(page, scale);
                let blocks =
                    |start: u32, length: u32| start / PDF_BLOCK..=(start + length - 1) / PDF_BLOCK;
                for row in blocks(area.top, area.height) {
                    for column in blocks(area.left, area.width) {
                        let (left, top) = (column * PDF_BLOCK, row * PDF_BLOCK);
                        if left >= whole.width || top >= whole.height {
                            continue;
                        }
                        let block = Area {
                            left,
                            top,
                            width: PDF_BLOCK.min(whole.width - left),
                            height: PDF_BLOCK.min(whole.height - top),
                        };
                        let source = Source::Pdf(*index, block, [page.width, page.height], scale);
                        let pdf = self.pdf.as_ref();
                        let draw = || pdf_area(pdf?, *index, page.width, page.height, block, scale);
                        if let Some(bitmap) = self.cache.get(source, draw) {
                            let offset = |block: u32, area: u32| block as i32 - area as i32;
                            target.draw_pixmap(
                                offset(left, area.left),
                                offset(top, area.top),
                                bitmap.as_ref(),
                                &PixmapPaint::default(),
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                }
            }
            Background::Image(image) => {
                let whole_page = Rect {
                    left: 0.0,
                    top: 0.0,
                    right: page.width,
                    bottom: page.height,
                };
                if let Some(data) = &image.data
                    && let Some(bitmap) = self
                        .cache
                        .get(Source::Background(data.clone()), || decode(data))
                {
                    place(target, bitmap, &whole_page, view);
                }
            }
        }
    }
}

/// What an element covers at most, in page units. Text has to be laid out to know that, and is returned instead.
pub fn bounds(element: &Element) -> Result<Rect, &vertex_xopp::Text> {
    match element {
        Element::Stroke(stroke) => Ok(stroke_bounds(stroke)),
        Element::Geometry(geometry) => {
            let strokes = geometry.fallback_strokes();
            Ok(union(strokes.iter().map(stroke_bounds)))
        }
        Element::Image(image) => Ok(union([image.rect])),
        Element::Tex(tex) => Ok(union([tex.rect])),
        Element::Text(text) => Err(text),
    }
}

fn stroke_bounds(stroke: &Stroke) -> Rect {
    let width = stroke.widths.iter().fold(stroke.width, |a, b| a.max(*b));
    // Square caps reach further than half of the width. The rest is for the rounding of pixels.
    let margin = width * 0.75 + 0.5;
    union(stroke.points.iter().map(|[x, y]| Rect {
        left: x - margin,
        top: y - margin,
        right: x + margin,
        bottom: y + margin,
    }))
}

/// Also puts the sides of mirrored rectangles in order.
fn union(parts: impl IntoIterator<Item = Rect>) -> Rect {
    let empty = Rect {
        left: f64::INFINITY,
        top: f64::INFINITY,
        right: f64::NEG_INFINITY,
        bottom: f64::NEG_INFINITY,
    };
    parts.into_iter().fold(empty, |all, part| Rect {
        left: all.left.min(part.left).min(part.right),
        top: all.top.min(part.top).min(part.bottom),
        right: all.right.max(part.right).max(part.left),
        bottom: all.bottom.max(part.bottom).max(part.top),
    })
}

/// Checks an image, and converts it unless every program that reads documents can show it as it is.
/// Also returns its width and height in pixels.
pub fn importable(data: Vec<u8>) -> Option<(Vec<u8>, [u32; 2])> {
    use image::ImageDecoder;
    use image::metadata::Orientation;
    let reader = image::ImageReader::new(std::io::Cursor::new(&data));
    let reader = reader.with_guessed_format().ok()?;
    let format = reader.format()?;
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    let common = matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg);
    if common && orientation == Orientation::NoTransforms {
        return Some((data, [image.width(), image.height()]));
    }
    image.apply_orientation(orientation);
    let mut converted = std::io::Cursor::new(vec![]);
    image
        .write_to(&mut converted, image::ImageFormat::Png)
        .ok()?;
    Some((converted.into_inner(), [image.width(), image.height()]))
}

/// Width and height of the pages of a PDF, in page units.
pub fn pdf_pages(data: &Arc<Vec<u8>>) -> Option<Vec<[f64; 2]>> {
    let data = data.clone();
    let read = move || {
        let pdf = Pdf::new(data).ok()?;
        let sizes = pdf.pages().iter().map(|page| {
            let (width, height) = page.render_dimensions();
            [f64::from(width), f64::from(height)]
        });
        Some(sizes.collect())
    };
    catch_unwind(AssertUnwindSafe(read)).ok()?
}

fn decode(data: &[u8]) -> Option<Pixmap> {
    let image = image::load_from_memory(data).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    let mut data = image.into_raw();
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(width, height)?)
}

fn formula(pdf: &Pdf, width: u32) -> Option<Pixmap> {
    let (from_width, from_height) = pdf.pages().first()?.render_dimensions();
    let scale = width as f32 / from_width;
    let height = (from_height * scale).ceil().clamp(1.0, MAX_SIDE as f32) as u32;
    let area = Area {
        left: 0,
        top: 0,
        width,
        height,
    };
    pdf_area(pdf, 0, from_width.into(), from_height.into(), area, scale)
}

/// Draws a PDF page that is stretched to `width` x `height` page units, transparent where it is empty.
fn pdf_area(
    pdf: &Pdf,
    index: usize,
    width: f64,
    height: f64,
    area: Area,
    scale: f32,
) -> Option<Pixmap> {
    let page = pdf.pages().get(index)?;
    let (from_width, from_height) = page.render_dimensions();
    let factor = |to: f64, from: f32| to * f64::from(scale) / f64::from(from);
    let transform = Affine::translate((-f64::from(area.left), -f64::from(area.top)))
        * Affine::scale_non_uniform(factor(width, from_width), factor(height, from_height))
        * page.initial_transform(true).to_kurbo();
    let (columns, rows) = (area.width.try_into().ok()?, area.height.try_into().ok()?);
    let draw = || {
        let mut context = vello_cpu::RenderContext::new(columns, rows);
        hayro::render_into(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &mut context,
            transform,
        );
        context.flush();
        let mut bitmap = vello_cpu::Pixmap::new(columns, rows);
        let settings = vello_cpu::RasterizerSettings::default();
        context.render_with(&mut bitmap, &mut vello_cpu::Resources::default(), settings);
        bitmap
    };
    // PDFs come from anywhere. One that trips the library must not take the notes on top of it along.
    let bitmap = catch_unwind(AssertUnwindSafe(draw)).ok()?;
    let size = tiny_skia::IntSize::from_wh(area.width, area.height)?;
    Pixmap::from_vec(bitmap.data_as_u8_slice().to_vec(), size)
}

fn place(target: &mut Pixmap, bitmap: &Pixmap, rect: &Rect, view: View) {
    let factor = |from: f64, to: f64, pixels: u32| (to - from) as f32 * view.scale / pixels as f32;
    let transform = Transform::from_row(
        factor(rect.left, rect.right, bitmap.width()),
        0.0,
        0.0,
        factor(rect.top, rect.bottom, bitmap.height()),
        rect.left as f32 * view.scale - view.left as f32,
        rect.top as f32 * view.scale - view.top as f32,
    );
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    target.draw_pixmap(0, 0, bitmap.as_ref(), &paint, transform, None);
}

fn paint(color: Color, alpha: u8) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color_rgba8(color.r, color.g, color.b, alpha);
    paint
}

fn polyline(points: &[[f64; 2]]) -> Option<tiny_skia::Path> {
    let mut path = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    path.move_to(first[0] as f32, first[1] as f32);
    rest.iter()
        .for_each(|p| path.line_to(p[0] as f32, p[1] as f32));
    path.finish()
}

/// Use this instead of `Pixmap::stroke_path`: that draws lines of up to one pixel in a way of its own, which garbles
/// them where they cross the edge of the bitmap.
fn draw_line(
    target: &mut Pixmap,
    path: &tiny_skia::Path,
    paint: &Paint,
    style: &tiny_skia::Stroke,
    view: View,
) {
    let dashed = style.dash.as_ref().map(|dash| path.dash(dash, view.scale));
    let path = match &dashed {
        Some(Some(dashed)) => dashed,
        Some(None) => return,
        None => path,
    };
    if let Some(outline) = path.stroke(style, view.scale) {
        target.fill_path(&outline, paint, FillRule::Winding, view.transform(), None);
    }
}

/// Lines below one pixel become lighter instead of thinner, as they would have gaps otherwise.
/// Returns the width in page units, and the opacity.
fn visible_width(width: f32, scale: f32) -> (f32, f32) {
    let pixels = width * scale;
    if pixels < 1.0 {
        (1.0 / scale, pixels)
    } else {
        (width, 1.0)
    }
}

/// Draws a single stroke on top of an area that was drawn before.
pub fn draw_stroke(target: &mut Pixmap, stroke: &Stroke, area: Area, scale: f32) {
    stroke_onto(target, stroke, View::new(area, scale));
}

fn stroke_onto(target: &mut Pixmap, stroke: &Stroke, view: View) {
    let transform = view.transform();
    let mut style = tiny_skia::Stroke {
        width: 0.0,
        line_cap: match stroke.cap {
            Cap::Round => LineCap::Round,
            Cap::Butt => LineCap::Butt,
            Cap::Square => LineCap::Square,
        },
        line_join: LineJoin::Round,
        ..Default::default()
    };
    let mut ink = paint(stroke.color, 255);
    if stroke.tool == Tool::Highlighter {
        ink = paint(stroke.color, HIGHLIGHTER_ALPHA);
        ink.blend_mode = BlendMode::Multiply;
    }
    let Some(path) = polyline(&stroke.points) else {
        return;
    };
    if let Some(fill) = stroke.fill {
        let mut paint = paint(stroke.color, fill);
        paint.blend_mode = ink.blend_mode;
        target.fill_path(&path, &paint, FillRule::Winding, transform, None);
    }
    if stroke.widths.is_empty() {
        let dashes: Vec<f32> = stroke.dashes.iter().map(|d| *d as f32).collect();
        style.dash = StrokeDash::new(dashes, 0.0);
        let (width, opacity) = visible_width(stroke.width as f32, view.scale);
        style.width = width;
        ink.shader.apply_opacity(opacity);
        draw_line(target, &path, &ink, &style, view);
        return;
    }
    for (segment, width) in stroke.points.windows(2).zip(&stroke.widths) {
        if let Some(path) = polyline(segment) {
            // The ends of transparent segments would add up to dots.
            style.width = (*width as f32).max(MIN_SEGMENT_WIDTH / view.scale);
            draw_line(target, &path, &ink, &style, view);
        }
    }
}

/// What geometry looks like.
pub fn geometry_strokes(geometry: &Geometry) -> Vec<Stroke> {
    let construction = geometry
        .object
        .edges()
        .iter()
        .map(|edge| edge.kind.is_construction());
    let edges = geometry.fallback_strokes().len() - geometry.object.edges().len();
    let construction = std::iter::repeat_n(false, edges).chain(construction);
    let strokes = geometry.fallback_strokes().into_iter().zip(construction);
    let strokes = strokes.map(|(mut stroke, construction)| {
        if construction {
            stroke.dashes = CONSTRUCTION_DASHES.map(f64::from).to_vec();
        }
        stroke
    });
    strokes.collect()
}
