// SPDX-License-Identifier: AGPL-3.0-or-later
//! PDFs with everything as lines and text. Pages of an annotated PDF are taken over as they are.

use std::collections::HashMap;
use std::sync::Arc;

use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target as LinkTarget};
use krilla::blend::BlendMode;
use krilla::color::rgb;
use krilla::configure::{ConfigurationBuilder, PdfVersion};
use krilla::destination::{Destination, XyzDestination};
use krilla::geom::{Path, PathBuilder, Point, Rect as Area, Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, LineCap, LineJoin, Stroke as Line, StrokeDash};
use krilla::pdf::PdfDocument;
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph, Tag};
use krilla::{Document as Writer, SerializeSettings};
use tiny_skia::PathSegment;
use vertex_render::{Entry, FontId, HIGHLIGHTER_ALPHA, Renderer, Target, TextRenderer, paper};
use vertex_xopp::{Background, Cap, Color, Document, Element, Page, Rect, Stroke, Text, Tool};

use crate::{ExportError, background_png, guarded, image_of};

/// Pixels per page unit for what cannot be taken over as it is.
const RASTER_SCALE: f32 = 200.0 / 72.0;

/// Writes the pages with these indices.
pub fn pdf(document: &Document, pages: &[usize]) -> Result<Vec<u8>, ExportError> {
    for page in pages {
        if *page >= document.pages.len() {
            return Err(ExportError::MissingPage(page + 1));
        }
    }
    let mut problem = String::new();
    // Damaged PDFs may be impossible to take over, but can be drawn nevertheless.
    for embed in [true, false] {
        let mut attempt = Export::new(document, embed);
        let result = guarded(|| Some(attempt.write(pages)));
        match result {
            Some(Ok(pdf)) => return Ok(pdf),
            Some(Err(error)) => problem = error,
            None => "unusable background".clone_into(&mut problem),
        }
    }
    Err(ExportError::Pdf(problem))
}

struct Export<'a> {
    document: &'a Document,
    renderer: Renderer,
    texts: TextRenderer,
    fonts: HashMap<(FontId, u16), Option<Font>>,
    /// Also the number of its pages.
    background: Option<(PdfDocument, usize)>,
}

fn color(color: Color) -> rgb::Color {
    rgb::Color::new(color.r, color.g, color.b)
}

fn opacity(alpha: u8) -> NormalizedF32 {
    NormalizedF32::new(f32::from(alpha) / 255.0).unwrap_or(NormalizedF32::ONE)
}

fn fill(tint: Color, alpha: u8) -> Fill {
    Fill {
        paint: color(tint).into(),
        opacity: opacity(alpha),
        ..Fill::default()
    }
}

fn line(tint: Color, alpha: u8, width: f64) -> Line {
    Line {
        paint: color(tint).into(),
        width: width as f32,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        opacity: opacity(alpha),
        ..Line::default()
    }
}

fn polyline(points: &[[f64; 2]]) -> Option<Path> {
    let mut path = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    path.move_to(first[0] as f32, first[1] as f32);
    rest.iter()
        .for_each(|[x, y]| path.line_to(*x as f32, *y as f32));
    path.finish()
}

fn converted(path: &tiny_skia::Path) -> Option<Path> {
    let mut to = PathBuilder::new();
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => to.move_to(p.x, p.y),
            PathSegment::LineTo(p) => to.line_to(p.x, p.y),
            PathSegment::QuadTo(a, p) => to.quad_to(a.x, a.y, p.x, p.y),
            PathSegment::CubicTo(a, b, p) => to.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y),
            PathSegment::Close => to.close(),
        }
    }
    to.finish()
}

/// Also returns the number of pages.
fn read_pdf(data: &Arc<Vec<u8>>) -> Option<(PdfDocument, usize)> {
    let pdf = krilla::pdf::Pdf::new(data.clone()).ok()?;
    let pages = pdf.pages().len();
    Some((PdfDocument::new(Arc::new(pdf)), pages))
}

fn draw_path(surface: &mut Surface, path: &Path, fill: Option<Fill>, line: Option<Line>) {
    surface.set_fill(fill);
    surface.set_stroke(line);
    surface.draw_path(path);
}

fn draw_stroke(surface: &mut Surface, stroke: &Stroke) {
    let highlights = stroke.tool == Tool::Highlighter;
    let alpha = if highlights {
        surface.push_blend_mode(BlendMode::Multiply);
        HIGHLIGHTER_ALPHA
    } else {
        255
    };
    if let (Some(inside), Some(path)) = (stroke.fill, polyline(&stroke.points)) {
        draw_path(surface, &path, Some(fill(stroke.color, inside)), None);
    }
    let style = |width: f64| Line {
        line_cap: match stroke.cap {
            Cap::Round => LineCap::Round,
            Cap::Butt => LineCap::Butt,
            Cap::Square => LineCap::Square,
        },
        dash: (!stroke.dashes.is_empty()).then(|| StrokeDash {
            array: stroke.dashes.iter().map(|length| *length as f32).collect(),
            offset: 0.0,
        }),
        ..line(stroke.color, alpha, width)
    };
    if stroke.widths.is_empty() {
        if let Some(path) = polyline(&stroke.points) {
            draw_path(surface, &path, None, Some(style(stroke.width)));
        }
    } else {
        // Segments of the same width become a single line.
        let mut start = 0;
        for part in stroke.widths.chunk_by(|a, b| a == b) {
            let end = (start + part.len()).min(stroke.points.len().saturating_sub(1));
            if let Some(path) = stroke.points.get(start..=end).and_then(polyline) {
                let line = Line {
                    dash: None,
                    ..style(part[0])
                };
                draw_path(surface, &path, None, Some(line));
            }
            start = end;
        }
    }
    if highlights {
        surface.pop();
    }
}

/// Draws something with its own size into a rectangle.
fn within(surface: &mut Surface, rect: &Rect, draw: impl FnOnce(&mut Surface, Size)) {
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    let size = Size::from_wh(width.abs() as f32, height.abs() as f32);
    let sign = |length: f64| if length < 0.0 { -1.0 } else { 1.0 };
    let (left, top) = (rect.left as f32, rect.top as f32);
    let place = Transform::from_row(sign(width), 0.0, 0.0, sign(height), left, top);
    if let Some(size) = size {
        surface.push_transform(&place);
        draw(surface, size);
        surface.pop();
    }
}

fn draw_image(surface: &mut Surface, rect: &Rect, data: &[u8]) {
    let Some((data, _)) = vertex_render::importable(data.to_vec()) else {
        return;
    };
    let is_png = data.starts_with(b"\x89PNG");
    let image = if is_png {
        Image::from_png(data.into(), true)
    } else {
        Image::from_jpeg(data.into(), true)
    };
    if let Ok(image) = image {
        within(surface, rect, |surface, size| {
            surface.draw_image(image, size)
        });
    }
}

fn whole(page: &Page) -> Rect {
    Rect {
        left: 0.0,
        top: 0.0,
        right: page.width,
        bottom: page.height,
    }
}

impl<'a> Export<'a> {
    fn new(document: &'a Document, embed: bool) -> Self {
        let data = document.pdf.as_ref().and_then(|pdf| pdf.data.as_ref());
        let data = data.filter(|_| embed);
        Self {
            document,
            renderer: Renderer::new(document),
            texts: TextRenderer::new(),
            fonts: HashMap::new(),
            background: data.and_then(|data| guarded(|| read_pdf(data))),
        }
    }

    fn write(&mut self, pages: &[usize]) -> Result<Vec<u8>, String> {
        let settings = SerializeSettings {
            // The version decides which PDFs can be taken over.
            configuration: ConfigurationBuilder::new()
                .with_version(PdfVersion::Pdf20)
                .finish()
                .map_err(|error| format!("{error:?}"))?,
            ..SerializeSettings::default()
        };
        let mut writer = Writer::new_with(settings);
        writer.set_metadata(Metadata::new().creator("VertexNote".into()));
        // Where the pages of the annotated PDF end up.
        let mut places = HashMap::new();
        for (to, from) in pages.iter().enumerate() {
            if let Background::Pdf { page } = self.document.pages[*from].background {
                let height = self.document.pages[*from].height;
                places.entry(page).or_insert((to, height));
            }
        }
        for index in pages {
            let page = &self.document.pages[*index];
            let settings = PageSettings::from_wh(page.width as f32, page.height as f32);
            let settings = settings.ok_or("a page has no size")?;
            let mut to = writer.start_page_with(settings);
            let mut surface = to.surface();
            self.draw_background(&mut surface, page);
            for layer in page.layers.iter().filter(|layer| layer.visible) {
                for element in &layer.elements {
                    self.draw(&mut surface, element);
                }
            }
            surface.finish();
            self.add_links(&mut to, page, &places);
            to.finish();
        }
        if let Some(outline) = outline(&self.renderer.outline(), &places) {
            writer.set_outline(outline);
        }
        writer.finish().map_err(|error| error.to_string())
    }

    fn draw_background(&mut self, surface: &mut Surface, page: &Page) {
        if !page.background_visible {
            return;
        }
        match &page.background {
            Background::Solid { color, style, .. } => {
                let mut area = PathBuilder::new();
                let (width, height) = (page.width as f32, page.height as f32);
                if let Some(rect) = Area::from_xywh(0.0, 0.0, width, height) {
                    area.push_rect(rect);
                }
                if let Some(area) = area.finish().filter(|_| *color != Color::WHITE) {
                    draw_path(surface, &area, Some(fill(*color, 255)), None);
                }
                for pattern in paper::patterns(*style, *color, width, height) {
                    let Some(path) = converted(&pattern.path) else {
                        continue;
                    };
                    if pattern.filled {
                        draw_path(surface, &path, Some(fill(pattern.color, 255)), None);
                    } else {
                        let line = Line {
                            line_cap: LineCap::Butt,
                            ..line(pattern.color, 255, f64::from(paper::LINE_WIDTH))
                        };
                        draw_path(surface, &path, None, Some(line));
                    }
                }
            }
            Background::Pdf { page: index } => {
                let pdf = self.background.as_ref();
                let pdf = pdf.filter(|(_, pages)| index < pages);
                if let Some((pdf, _)) = pdf {
                    within(surface, &whole(page), |surface, size| {
                        surface.draw_pdf_page(pdf, size, *index);
                    });
                } else if let Some(png) = background_png(&mut self.renderer, page, RASTER_SCALE) {
                    draw_image(surface, &whole(page), &png);
                }
            }
            Background::Image(_) => {
                if let Some(data) = image_of(page) {
                    draw_image(surface, &whole(page), data);
                }
            }
        }
    }

    fn draw(&mut self, surface: &mut Surface, element: &Element) {
        match element {
            Element::Stroke(stroke) => draw_stroke(surface, stroke),
            Element::Geometry(geometry) => {
                let strokes = vertex_render::geometry_strokes(geometry);
                strokes.iter().for_each(|s| draw_stroke(surface, s));
            }
            Element::Image(image) => draw_image(surface, &image.rect, &image.data),
            Element::Text(text) => self.draw_text(surface, text),
            Element::Tex(tex) => {
                let data = Arc::new(tex.data.clone());
                match guarded(|| read_pdf(&data)).filter(|(_, pages)| *pages > 0) {
                    Some((pdf, _)) => within(surface, &tex.rect, |surface, size| {
                        surface.draw_pdf_page(&pdf, size, 0);
                    }),
                    None => draw_image(surface, &tex.rect, &tex.data),
                }
            }
        }
    }

    fn draw_text(&mut self, surface: &mut Surface, text: &Text) {
        for run in self.texts.runs(text) {
            let key = (run.font, run.weight);
            let texts = &self.texts;
            let font = self.fonts.entry(key).or_insert_with(|| {
                let (data, index) = texts.font_file(run.font)?;
                let weight = [(Tag::new(b"wght"), f32::from(run.weight))];
                Font::new_variable(data.into(), index, &weight)
            });
            let Some(font) = font.clone() else {
                continue;
            };
            let glyphs: Vec<_> = run
                .glyphs
                .iter()
                .map(|glyph| {
                    let relative = |length: f32| length / run.size;
                    KrillaGlyph::new(
                        GlyphId::new(u32::from(glyph.id)),
                        relative(glyph.advance),
                        relative(glyph.offset[0]),
                        relative(glyph.offset[1]),
                        0.0,
                        glyph.range.clone(),
                        None,
                    )
                })
                .collect();
            surface.set_fill(Some(fill(text.color, 255)));
            surface.set_stroke(None);
            let [x, y] = run.start;
            let slant = if run.slanted { -0.25 } else { 0.0 };
            surface.push_transform(&Transform::from_row(1.0, 0.0, slant, 1.0, x, y));
            let start = Point::from_xy(0.0, 0.0);
            surface.draw_glyphs(start, &glyphs, font, &run.text, run.size, false);
            surface.pop();
        }
    }

    /// The links of an annotated PDF.
    fn add_links(
        &self,
        to: &mut krilla::page::Page,
        page: &Page,
        places: &HashMap<usize, (usize, f64)>,
    ) {
        let Background::Pdf { page: index } = page.background else {
            return;
        };
        let content = self.renderer.read(index, [page.width, page.height]);
        for link in content.map(|content| content.links).unwrap_or_default() {
            let Rect {
                left,
                top,
                right,
                bottom,
            } = link.rect;
            let area = Area::from_ltrb(left as f32, top as f32, right as f32, bottom as f32);
            let target = match &link.target {
                Target::Uri(uri) => Some(LinkTarget::Action(Action::Link(LinkAction::new(
                    uri.clone(),
                )))),
                target => place(target, places)
                    .map(|place| LinkTarget::Destination(Destination::Xyz(place))),
            };
            if let (Some(area), Some(target)) = (area, target) {
                let link = LinkAnnotation::new(area, target);
                to.add_annotation(Annotation::new_link(link, None));
            }
        }
    }
}

fn place(target: &Target, places: &HashMap<usize, (usize, f64)>) -> Option<XyzDestination> {
    let Target::Page(page, y) = target else {
        return None;
    };
    let (page, height) = places.get(page)?;
    Some(XyzDestination::new(
        *page,
        Point::from_xy(0.0, (y * height) as f32),
    ))
}

/// Leaves out entries that lead to pages which are not exported.
fn outline(entries: &[Entry], places: &HashMap<usize, (usize, f64)>) -> Option<Outline> {
    fn attach(parents: &mut Vec<(usize, OutlineNode)>, outline: &mut Outline) {
        if let Some((_, node)) = parents.pop() {
            match parents.last_mut() {
                Some((_, parent)) => parent.push_child(node),
                None => outline.push_child(node),
            }
        }
    }
    let mut outline = Outline::new();
    let mut parents: Vec<(usize, OutlineNode)> = vec![];
    let mut any = false;
    for entry in entries {
        let Some(place) = entry.target.as_ref().and_then(|t| place(t, places)) else {
            continue;
        };
        any = true;
        while parents
            .last()
            .is_some_and(|(depth, _)| *depth >= entry.depth)
        {
            attach(&mut parents, &mut outline);
        }
        parents.push((entry.depth, OutlineNode::new(entry.title.clone(), place)));
    }
    while !parents.is_empty() {
        attach(&mut parents, &mut outline);
    }
    any.then_some(outline)
}
