// SPDX-License-Identifier: AGPL-3.0-or-later
use cosmic_text::{
    Attrs, Buffer, CacheKey, CacheKeyFlags, Color, Family, FontSystem, LayoutGlyph, Metrics,
    Shaping, Style, SwashCache, Weight,
};
use tiny_skia::{Pixmap, PremultipliedColorU8};
use vertex_xopp::{Rect, Text};

use crate::View;

const LINE_HEIGHT: f32 = 1.2;

pub struct TextRenderer {
    fonts: FontSystem,
    glyphs: SwashCache,
}

/// Splits a Pango description such as "DejaVu Sans Bold Italic".
fn parse_font(description: &str) -> (String, Weight, Style) {
    let (mut weight, mut style) = (Weight::NORMAL, Style::Normal);
    let mut words: Vec<_> = description.split_whitespace().collect();
    while words.len() > 1 {
        match words[words.len() - 1].to_ascii_lowercase().as_str() {
            "bold" => weight = Weight::BOLD,
            "light" => weight = Weight::LIGHT,
            "medium" => weight = Weight::MEDIUM,
            "italic" => style = Style::Italic,
            "oblique" => style = Style::Oblique,
            "regular" | "normal" => {}
            _ => break,
        }
        words.pop();
    }
    (words.join(" "), weight, style)
}

/// Family, and whether it is bold and italic.
pub fn font_parts(description: &str) -> (String, bool, bool) {
    let (family, weight, style) = parse_font(description);
    (family, weight == Weight::BOLD, style != Style::Normal)
}

/// The opposite of [`font_parts`].
pub fn describe_font(family: &str, bold: bool, italic: bool) -> String {
    let bold = if bold { " Bold" } else { "" };
    let italic = if italic { " Italic" } else { "" };
    format!("{family}{bold}{italic}")
}

pub type FontId = cosmic_text::fontdb::ID;

/// What the description of a font means.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
}

pub fn font(description: &str) -> Font {
    let (family, weight, style) = parse_font(description);
    let family = match family.to_ascii_lowercase().as_str() {
        "sans" => "sans-serif".to_owned(),
        "mono" => "monospace".to_owned(),
        _ => family,
    };
    Font {
        family,
        weight: weight.0,
        italic: style != Style::Normal,
    }
}

/// Glyphs of the same font next to each other.
#[derive(Clone, Debug)]
pub struct Run {
    pub font: FontId,
    pub weight: u16,
    pub size: f32,
    /// Whether the font has no italic letters, so that upright ones are used instead.
    pub slanted: bool,
    /// Where the base line starts on the page.
    pub start: [f32; 2],
    pub text: String,
    pub glyphs: Vec<Glyph>,
}

#[derive(Clone, Debug)]
pub struct Glyph {
    pub id: u16,
    pub advance: f32,
    pub offset: [f32; 2],
    /// Part of [`Run::text`].
    pub range: std::ops::Range<usize>,
}

impl Default for TextRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextRenderer {
    pub fn new() -> Self {
        Self {
            fonts: FontSystem::new(),
            glyphs: SwashCache::new(),
        }
    }

    /// Names of all fonts that can be used.
    pub fn families(&self) -> Vec<String> {
        let faces = self.fonts.db().faces();
        let names = faces.filter_map(|face| Some(face.families.first()?.0.clone()));
        // Those of the system that are not for people.
        let names = names.filter(|name| !name.starts_with(['.', '@']));
        let names: std::collections::BTreeSet<_> = names.collect();
        names.into_iter().collect()
    }

    fn layout(&mut self, text: &Text, size: f32) -> Buffer {
        let (name, weight, style) = parse_font(&text.font);
        let family = match name.to_ascii_lowercase().as_str() {
            "sans" | "sans-serif" => Family::SansSerif,
            "serif" => Family::Serif,
            "mono" | "monospace" => Family::Monospace,
            _ => Family::Name(&name),
        };
        let attrs = Attrs::new().family(family).weight(weight).style(style);
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, size * LINE_HEIGHT));
        buffer.set_size(None, None);
        buffer.set_text(&text.text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
    }

    /// Generous, as glyphs may extend beyond their line.
    pub fn bounds(&mut self, text: &Text) -> Rect {
        let margin = text.size.clamp(0.5, 4096.0);
        let frame = self.frame(text);
        Rect {
            left: frame.left - margin,
            top: frame.top - margin,
            right: frame.right + 0.05 * (frame.right - frame.left) + margin,
            bottom: frame.bottom + margin,
        }
    }

    /// The place that the lines take.
    pub fn frame(&mut self, text: &Text) -> Rect {
        let size = (text.size as f32).clamp(0.5, 4096.0);
        let buffer = self.layout(text, size);
        let runs = buffer.layout_runs();
        let (width, height) = runs.fold((0f32, 0f32), |(width, height), run| {
            (
                width.max(run.line_w),
                height.max(run.line_top + run.line_height),
            )
        });
        Rect {
            left: text.x,
            top: text.y,
            right: text.x + f64::from(width),
            bottom: text.y + f64::from(height),
        }
    }

    /// The height of the base line of every line.
    pub fn base_lines(&mut self, text: &Text) -> Vec<f64> {
        let size = (text.size as f32).clamp(0.5, 4096.0);
        let buffer = self.layout(text, size);
        let mut lines = vec![];
        for run in buffer.layout_runs() {
            if lines.len() <= run.line_i {
                lines.push(text.y + f64::from(run.line_y));
            }
        }
        lines
    }

    /// The glyphs of a text, for formats that contain fonts.
    pub fn runs(&mut self, text: &Text) -> Vec<Run> {
        let size = (text.size as f32).clamp(0.5, 4096.0);
        let buffer = self.layout(text, size);
        let mut runs = vec![];
        for line in buffer.layout_runs() {
            let same = |a: &LayoutGlyph, b: &LayoutGlyph| {
                (a.font_id, a.font_weight, a.cache_key_flags)
                    == (b.font_id, b.font_weight, b.cache_key_flags)
            };
            for glyphs in line.glyphs.chunk_by(same) {
                let first = &glyphs[0];
                let slanted = first.cache_key_flags.contains(CacheKeyFlags::FAKE_ITALIC);
                let glyphs = glyphs.iter().map(|glyph| Glyph {
                    id: glyph.glyph_id,
                    advance: glyph.w,
                    offset: [
                        glyph.x_offset * glyph.font_size,
                        glyph.y_offset * glyph.font_size,
                    ],
                    range: glyph.start..glyph.end,
                });
                runs.push(Run {
                    font: first.font_id,
                    weight: first.font_weight.0,
                    size,
                    slanted,
                    start: [text.x as f32 + first.x, text.y as f32 + line.line_y],
                    text: line.text.to_owned(),
                    glyphs: glyphs.collect(),
                });
            }
        }
        runs
    }

    /// The contents of a font file, and the number of the font in it.
    pub fn font_file(&self, font: FontId) -> Option<(Vec<u8>, u32)> {
        let read = |data: &[u8], index: u32| (data.to_vec(), index);
        self.fonts.db().with_face_data(font, read)
    }

    pub(crate) fn draw(&mut self, target: &mut Pixmap, text: &Text, view: View) {
        let size = text.size as f32 * view.scale;
        if !(0.5..=4096.0).contains(&size) {
            return;
        }
        let buffer = self.layout(text, size);
        let origin = [text.x as f32 * view.scale, text.y as f32 * view.scale];
        let (width, height) = (target.width() as i32, target.height() as i32);
        let color = Color::rgb(text.color.r, text.color.g, text.color.b);
        let pixels = target.pixels_mut();
        for line in buffer.layout_runs() {
            for glyph in line.glyphs {
                // Exact to a quarter of a pixel, and the same in every part of a page.
                let x = origin[0] + glyph.x + glyph.x_offset * glyph.font_size;
                let y = origin[1] + line.line_y + glyph.y - glyph.y_offset * glyph.font_size;
                // Fractions of pixels are counted upwards, like everything in fonts.
                let (key, x, up) = CacheKey::new(
                    glyph.font_id,
                    glyph.glyph_id,
                    glyph.font_size,
                    (x, -y),
                    glyph.font_weight,
                    // Letters keep their shape when zooming.
                    glyph.cache_key_flags | CacheKeyFlags::DISABLE_HINTING,
                );
                let (left, top) = (x - view.left as i32, -up - view.top as i32);
                let put = |x: i32, y: i32, color: Color| {
                    let (x, y) = (left + x, top + y);
                    if (0..width).contains(&x) && (0..height).contains(&y) {
                        let pixel = &mut pixels[(y * width + x) as usize];
                        *pixel = blend(*pixel, color);
                    }
                };
                self.glyphs.with_pixels(&mut self.fonts, key, color, put);
            }
        }
    }
}

fn blend(below: PremultipliedColorU8, above: Color) -> PremultipliedColorU8 {
    let alpha = u16::from(above.a());
    let mix = |below: u8, above: u8| {
        ((u16::from(above) * alpha + u16::from(below) * (255 - alpha) + 127) / 255) as u8
    };
    let a = mix(below.alpha(), 255);
    let channel = |b, c| mix(b, c).min(a);
    PremultipliedColorU8::from_rgba(
        channel(below.red(), above.r()),
        channel(below.green(), above.g()),
        channel(below.blue(), above.b()),
        a,
    )
    .unwrap_or(below)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Center of the ink of a text at a position.
    fn center(x: f64, y: f64) -> [f64; 2] {
        let text = Text {
            text: "o".into(),
            font: "Sans".into(),
            size: 20.0,
            x,
            y,
            color: vertex_xopp::Color::BLACK,
            audio: None,
        };
        let mut target = Pixmap::new(60, 60).unwrap();
        let view = View {
            left: 0,
            top: 0,
            scale: 1.0,
        };
        TextRenderer::new().draw(&mut target, &text, view);
        let mut sums = [0.0; 3];
        for (index, pixel) in target.pixels().iter().enumerate() {
            let ink = f64::from(pixel.alpha());
            sums[0] += ink * (index % 60) as f64;
            sums[1] += ink * (index / 60) as f64;
            sums[2] += ink;
        }
        assert!(sums[2] > 0.0);
        [sums[0] / sums[2], sums[1] / sums[2]]
    }

    #[test]
    fn text_is_placed_between_pixels() {
        let [x, y] = center(10.0, 10.0);
        let [moved_x, moved_y] = center(10.75, 10.75);
        assert!((moved_x - x - 0.75).abs() < 0.15, "{}", moved_x - x);
        assert!((moved_y - y - 0.75).abs() < 0.15, "{}", moved_y - y);
    }

    #[test]
    fn font_descriptions() {
        for description in [
            "Sans",
            "DejaVu Sans Bold",
            "C059 Italic",
            "Arial Bold Italic",
        ] {
            let (family, bold, italic) = font_parts(description);
            assert_eq!(describe_font(&family, bold, italic), description);
        }
        let parsed = parse_font("DejaVu Sans Bold Italic");
        assert_eq!(parsed, ("DejaVu Sans".into(), Weight::BOLD, Style::Italic));
        assert_eq!(parse_font("Bold").0, "Bold");
    }
}
