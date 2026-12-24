// SPDX-License-Identifier: AGPL-3.0-or-later
//! SVG with text that stays text. PDFs and formulas are included as images.

use std::fmt::Write;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tiny_skia::PathSegment;
use vertex_render::{HIGHLIGHTER_ALPHA, Renderer, TextRenderer, paper};
use vertex_xopp::{Background, Cap, Color, Document, Element, Page, Rect, Stroke, Text, Tool};

use crate::{ExportError, background_png, image_of};

const RASTER_SCALE: f32 = 3.0;

fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            // Not allowed in XML at all.
            letter if letter < ' ' && !matches!(letter, '\t' | '\n') => {}
            _ => escaped.push(letter),
        }
    }
    escaped
}

fn hex(Color { r, g, b }: Color) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Short, but exact to a thousandth.
fn number(value: f64) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

fn polyline(points: &[[f64; 2]]) -> String {
    let mut path = String::new();
    for (index, [x, y]) in points.iter().enumerate() {
        let command = if index == 0 { 'M' } else { 'L' };
        let _ = write!(path, "{command}{} {}", number(*x), number(*y));
    }
    path
}

fn converted(path: &tiny_skia::Path) -> String {
    let mut to = String::new();
    let mut add = |command: char, points: &[tiny_skia::Point]| {
        to.push(command);
        let points = points.iter().flat_map(|p| [p.x, p.y]);
        let numbers: Vec<_> = points.map(|value| number(f64::from(value))).collect();
        to.push_str(&numbers.join(" "));
    };
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => add('M', &[p]),
            PathSegment::LineTo(p) => add('L', &[p]),
            PathSegment::QuadTo(a, p) => add('Q', &[a, p]),
            PathSegment::CubicTo(a, b, p) => add('C', &[a, b, p]),
            PathSegment::Close => add('Z', &[]),
        }
    }
    to
}

struct Writer {
    svg: String,
    renderer: Renderer,
    texts: TextRenderer,
}

/// A page with everything that is visible.
pub fn svg(document: &Document, page: usize) -> Result<String, ExportError> {
    let page = document
        .pages
        .get(page)
        .ok_or(ExportError::MissingPage(page + 1))?;
    let (width, height) = (number(page.width), number(page.height));
    let mut writer = Writer {
        svg: format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" \
             width=\"{width}pt\" height=\"{height}pt\" viewBox=\"0 0 {width} {height}\">\n"
        ),
        renderer: Renderer::new(document),
        texts: TextRenderer::new(),
    };
    writer.background(page);
    for layer in page.layers.iter().filter(|layer| layer.visible) {
        writer.svg.push_str("<g>\n");
        for element in &layer.elements {
            writer.element(element);
        }
        writer.svg.push_str("</g>\n");
    }
    writer.svg.push_str("</svg>\n");
    Ok(writer.svg)
}

impl Writer {
    fn path(&mut self, path: &str, attributes: &str) {
        let _ = writeln!(self.svg, "<path d=\"{path}\" {attributes}/>");
    }

    fn image(&mut self, rect: &Rect, data: &[u8]) {
        let Some((data, _)) = vertex_render::importable(data.to_vec()) else {
            return;
        };
        let kind = if data.starts_with(b"\x89PNG") {
            "png"
        } else {
            "jpeg"
        };
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        // Mirrored images have negative sizes, which SVG does not know.
        let place = format!(
            "translate({} {}) scale({} {})",
            number(rect.left),
            number(rect.top),
            width.signum(),
            height.signum()
        );
        let _ = writeln!(
            self.svg,
            "<image transform=\"{place}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" \
             href=\"data:image/{kind};base64,{}\"/>",
            number(width.abs()),
            number(height.abs()),
            STANDARD.encode(data)
        );
    }

    fn background(&mut self, page: &Page) {
        if !page.background_visible {
            return;
        }
        let whole = Rect {
            left: 0.0,
            top: 0.0,
            right: page.width,
            bottom: page.height,
        };
        match &page.background {
            Background::Solid { color, style, .. } => {
                let paper = hex(*color);
                let _ = writeln!(
                    self.svg,
                    "<rect width=\"100%\" height=\"100%\" fill=\"{paper}\"/>"
                );
                let (width, height) = (page.width as f32, page.height as f32);
                for pattern in paper::patterns(*style, *color, width, height) {
                    let color = hex(pattern.color);
                    let attributes = if pattern.filled {
                        format!("fill=\"{color}\"")
                    } else {
                        let width = paper::LINE_WIDTH;
                        format!("fill=\"none\" stroke=\"{color}\" stroke-width=\"{width}\"")
                    };
                    self.path(&converted(&pattern.path), &attributes);
                }
            }
            Background::Pdf { .. } => {
                if let Some(png) = background_png(&mut self.renderer, page, RASTER_SCALE) {
                    self.image(&whole, &png);
                }
            }
            Background::Image(_) => {
                if let Some(data) = image_of(page) {
                    self.image(&whole, data);
                }
            }
        }
    }

    fn element(&mut self, element: &Element) {
        match element {
            Element::Stroke(stroke) => self.stroke(stroke),
            Element::Geometry(geometry) => {
                let strokes = vertex_render::geometry_strokes(geometry);
                strokes.iter().for_each(|stroke| self.stroke(stroke));
            }
            Element::Text(text) => self.text(text),
            Element::Image(image) => self.image(&image.rect, &image.data),
            Element::Tex(tex) => {
                let size = [
                    tex.rect.right - tex.rect.left,
                    tex.rect.bottom - tex.rect.top,
                ];
                let mut moved = tex.clone();
                moved.rect = Rect {
                    left: 0.0,
                    top: 0.0,
                    right: size[0].abs(),
                    bottom: size[1].abs(),
                };
                let formula = [std::sync::Arc::new(Element::Tex(moved))];
                let size = size.map(f64::abs);
                let bitmap = self.renderer.elements(&formula, size, RASTER_SCALE);
                if let Some(png) = bitmap.and_then(|bitmap| bitmap.encode_png().ok()) {
                    self.image(&tex.rect, &png);
                }
            }
        }
    }

    fn stroke(&mut self, stroke: &Stroke) {
        let color = hex(stroke.color);
        let highlights = stroke.tool == Tool::Highlighter;
        let look = if highlights {
            let opacity = f32::from(HIGHLIGHTER_ALPHA) / 255.0;
            format!(" stroke-opacity=\"{opacity:.3}\" style=\"mix-blend-mode:multiply\"")
        } else {
            String::new()
        };
        if let Some(fill) = stroke.fill {
            let opacity = f32::from(fill) / 255.0;
            let attributes = format!("fill=\"{color}\" fill-opacity=\"{opacity:.3}\"");
            self.path(&polyline(&stroke.points), &attributes);
        }
        let cap = match stroke.cap {
            Cap::Round => "round",
            Cap::Butt => "butt",
            Cap::Square => "square",
        };
        let style = |width: f64| {
            let width = number(width);
            format!(
                "fill=\"none\" stroke=\"{color}\" stroke-width=\"{width}\" \
                 stroke-linecap=\"{cap}\" stroke-linejoin=\"round\"{look}"
            )
        };
        if stroke.widths.is_empty() {
            let mut attributes = style(stroke.width);
            if !stroke.dashes.is_empty() {
                let dashes: Vec<_> = stroke.dashes.iter().map(|d| number(*d)).collect();
                let _ = write!(attributes, " stroke-dasharray=\"{}\"", dashes.join(" "));
            }
            self.path(&polyline(&stroke.points), &attributes);
            return;
        }
        let mut start = 0;
        for part in stroke.widths.chunk_by(|a, b| a == b) {
            let end = (start + part.len()).min(stroke.points.len().saturating_sub(1));
            if let Some(points) = stroke.points.get(start..=end) {
                self.path(&polyline(points), &style(part[0]));
            }
            start = end;
        }
    }

    fn text(&mut self, text: &Text) {
        let font = vertex_render::font(&text.font);
        let style = if font.italic { "italic" } else { "normal" };
        let _ = write!(
            self.svg,
            "<text font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" font-style=\"{style}\" \
             fill=\"{}\" xml:space=\"preserve\">",
            escaped(&font.family),
            number(text.size),
            font.weight,
            hex(text.color)
        );
        for (line, base) in text.text.split('\n').zip(self.texts.base_lines(text)) {
            let _ = write!(
                self.svg,
                "<tspan x=\"{}\" y=\"{}\">{}</tspan>",
                number(text.x),
                number(base),
                escaped(line)
            );
        }
        self.svg.push_str("</text>\n");
    }
}
