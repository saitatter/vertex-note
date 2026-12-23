// SPDX-License-Identifier: AGPL-3.0-or-later
use cosmic_text::{
    Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight,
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

    pub(crate) fn draw(&mut self, target: &mut Pixmap, text: &Text, view: View) {
        let size = text.size as f32 * view.scale;
        if !(0.5..=4096.0).contains(&size) {
            return;
        }
        let mut buffer = self.layout(text, size);
        let (left, top) = (
            (text.x as f32 * view.scale) as i32 - view.left as i32,
            (text.y as f32 * view.scale) as i32 - view.top as i32,
        );
        let (width, height) = (target.width() as i32, target.height() as i32);
        let color = Color::rgb(text.color.r, text.color.g, text.color.b);
        let pixels = target.pixels_mut();
        buffer.draw(
            &mut self.fonts,
            &mut self.glyphs,
            color,
            |x, y, w, h, color| {
                for y in (top + y).max(0)..(top + y + h as i32).min(height) {
                    for x in (left + x).max(0)..(left + x + w as i32).min(width) {
                        let pixel = &mut pixels[(y * width + x) as usize];
                        *pixel = blend(*pixel, color);
                    }
                }
            },
        );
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

    #[test]
    fn font_descriptions() {
        let parsed = parse_font("DejaVu Sans Bold Italic");
        assert_eq!(parsed, ("DejaVu Sans".into(), Weight::BOLD, Style::Italic));
        assert_eq!(parse_font("Bold").0, "Bold");
    }
}
