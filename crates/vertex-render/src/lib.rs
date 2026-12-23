// SPDX-License-Identifier: AGPL-3.0-or-later
//! Draws document pages into bitmaps, on the CPU and without any UI toolkit.

mod paper;
mod text;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use tiny_skia::{
    BlendMode, FillRule, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint,
    StrokeDash, Transform,
};
use vertex_xopp::{Background, Cap, Color, Document, Element, Geometry, Rect, Stroke, Tool};

/// Opacity of highlighter strokes.
const HIGHLIGHTER_ALPHA: u8 = 120;
const CONSTRUCTION_DASHES: [f32; 2] = [4.0, 3.0];
/// Bitmaps above this size are a sign of a broken document rather than of a large page.
const MAX_SIDE: f64 = 16384.0;

/// Premultiplied RGBA bitmap.
pub use tiny_skia::Pixmap as Bitmap;

/// Caches fonts and the background PDF between pages.
pub struct Renderer {
    text: text::TextRenderer,
    pdf: Option<Pdf>,
}

impl Renderer {
    pub fn new(document: &Document) -> Self {
        let data = document.pdf.as_ref().and_then(|pdf| pdf.data.clone());
        Self {
            text: text::TextRenderer::new(),
            pdf: data.and_then(|data| Pdf::new(data).ok()),
        }
    }

    /// Draws a page at `scale` pixels per point. Returns `None` for unknown pages and unusable sizes.
    pub fn page(&mut self, document: &Document, index: usize, scale: f32) -> Option<Pixmap> {
        let page = document.pages.get(index)?;
        let side = |length: f64| {
            let pixels = (length * f64::from(scale)).ceil();
            (1.0..=MAX_SIDE).contains(&pixels).then_some(pixels as u32)
        };
        let mut target = Pixmap::new(side(page.width)?, side(page.height)?)?;
        let whole_page = Rect {
            left: 0.0,
            top: 0.0,
            right: page.width,
            bottom: page.height,
        };

        target.fill(tiny_skia::Color::WHITE);
        match &page.background {
            Background::Solid { color, style, .. } => {
                target.fill(tiny_skia::Color::from_rgba8(color.r, color.g, color.b, 255));
                paper::draw(
                    &mut target,
                    *style,
                    *color,
                    page.width as f32,
                    page.height as f32,
                    scale,
                );
            }
            Background::Pdf { page } => {
                if let Some(bitmap) = self
                    .pdf
                    .as_ref()
                    .and_then(|pdf| pdf_page(pdf, *page, target.width()))
                {
                    place(&mut target, &bitmap, &whole_page, scale);
                }
            }
            Background::Image(image) => {
                if let Some(bitmap) = image.data.as_deref().and_then(decode) {
                    place(&mut target, &bitmap, &whole_page, scale);
                }
            }
        }
        for element in page.layers.iter().flat_map(|layer| &layer.elements) {
            match element {
                Element::Stroke(stroke) => draw_stroke(&mut target, stroke, scale),
                Element::Geometry(geometry) => draw_geometry(&mut target, geometry, scale),
                Element::Text(text) => self.text.draw(&mut target, text, scale),
                Element::Image(image) => {
                    if let Some(bitmap) = decode(&image.data) {
                        place(&mut target, &bitmap, &image.rect, scale);
                    }
                }
                Element::Tex(tex) => {
                    let width = ((tex.rect.right - tex.rect.left) * f64::from(scale)).ceil();
                    let bitmap = match Pdf::new(tex.data.clone()) {
                        Ok(pdf) if width <= MAX_SIDE => pdf_page(&pdf, 0, (width as u32).max(1)),
                        _ => decode(&tex.data),
                    };
                    if let Some(bitmap) = bitmap {
                        place(&mut target, &bitmap, &tex.rect, scale);
                    }
                }
            }
        }
        Some(target)
    }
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

/// Renders a PDF page, transparent where the page is empty, `width` pixels wide.
fn pdf_page(pdf: &Pdf, index: usize, width: u32) -> Option<Pixmap> {
    let page = pdf.pages().get(index)?;
    let scale = width as f32 / page.render_dimensions().0;
    let settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        ..Default::default()
    };
    let cache = RenderCache::new();
    let interpreter = InterpreterSettings::default();
    let bitmap = hayro::render(
        page,
        &cache,
        &interpreter,
        &RenderSettings::default(),
        &settings,
    );
    let size = tiny_skia::IntSize::from_wh(bitmap.width().into(), bitmap.height().into())?;
    Pixmap::from_vec(bitmap.data_as_u8_slice().to_vec(), size)
}

fn place(target: &mut Pixmap, bitmap: &Pixmap, rect: &Rect, scale: f32) {
    let factor = |from: f64, to: f64, pixels: u32| (to - from) as f32 * scale / pixels as f32;
    let transform = Transform::from_row(
        factor(rect.left, rect.right, bitmap.width()),
        0.0,
        0.0,
        factor(rect.top, rect.bottom, bitmap.height()),
        rect.left as f32 * scale,
        rect.top as f32 * scale,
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

/// Draws a single stroke on top of an already rendered page, e.g. while it is being written.
pub fn draw_stroke(target: &mut Pixmap, stroke: &Stroke, scale: f32) {
    let transform = Transform::from_scale(scale, scale);
    let mut style = tiny_skia::Stroke {
        width: stroke.width as f32,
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
        target.stroke_path(&path, &ink, &style, transform, None);
        return;
    }
    for (segment, width) in stroke.points.windows(2).zip(&stroke.widths) {
        if let Some(path) = polyline(segment) {
            style.width = *width as f32;
            target.stroke_path(&path, &ink, &style, transform, None);
        }
    }
}

fn draw_geometry(target: &mut Pixmap, geometry: &Geometry, scale: f32) {
    let construction = geometry
        .object
        .edges()
        .iter()
        .map(|edge| edge.kind.is_construction());
    let edges = geometry.fallback_strokes().len() - geometry.object.edges().len();
    let construction = std::iter::repeat_n(false, edges).chain(construction);
    for (mut stroke, construction) in geometry.fallback_strokes().into_iter().zip(construction) {
        if construction {
            stroke.dashes = CONSTRUCTION_DASHES.map(f64::from).to_vec();
        }
        draw_stroke(target, &stroke, scale);
    }
}
