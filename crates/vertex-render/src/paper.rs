// SPDX-License-Identifier: GPL-3.0-or-later
//! Paper styles, with the measurements used by Xournal++.

use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Stroke};
use vertex_xopp::{Color, PaperStyle};

use crate::{View, draw_line, visible_width};

/// 5 mm.
const SQUARE: f32 = 14.17;
pub const LINE_WIDTH: f32 = 0.5;
const DOT_RADIUS: f32 = 0.75;
const RULE_SPACING: f32 = 24.0;
const HEADER: f32 = 80.0;
const FOOTER: f32 = 60.0;
const LINED_MARGIN: f32 = 72.0;
const STAFF_MARGIN: f32 = 50.0;
const STAFF_SPACING: f32 = 40.0;
const STAFF_LINE_SPACING: f32 = 5.0;

fn steps(from: f32, to: f32, step: f32) -> impl Iterator<Item = f32> {
    (0..)
        .map(move |i| from + i as f32 * step)
        .take_while(move |v| *v < to)
}

/// Lines or dots of one color, in page units.
pub struct Pattern {
    pub path: Path,
    pub color: Color,
    /// Whether the path is filled instead of drawn with [`LINE_WIDTH`].
    pub filled: bool,
}

pub fn patterns(style: PaperStyle, paper: Color, width: f32, height: f32) -> Vec<Pattern> {
    let luminance =
        0.299 * f32::from(paper.r) + 0.587 * f32::from(paper.g) + 0.114 * f32::from(paper.b);
    let pick = |light: u32, dark: u32| Color::hex(if luminance < 128.0 { dark } else { light });
    let gray = pick(0xbdbdbd, 0x434343);
    let row = SQUARE * 3f32.sqrt() / 2.0;

    let mut lines = PathBuilder::new();
    let mut line = |x0: f32, y0: f32, x1: f32, y1: f32| {
        lines.move_to(x0, y0);
        lines.line_to(x1, y1);
    };
    let mut dots = PathBuilder::new();
    let color = match style {
        PaperStyle::Plain => return vec![],
        PaperStyle::Ruled | PaperStyle::Lined => {
            steps(HEADER, height - FOOTER, RULE_SPACING).for_each(|y| line(0.0, y, width, y));
            pick(0x40a0ff, 0x434343)
        }
        PaperStyle::Graph => {
            steps(SQUARE, width - 1.0, SQUARE).for_each(|x| line(x, 0.0, x, height));
            steps(SQUARE, height - 1.0, SQUARE).for_each(|y| line(0.0, y, width, y));
            gray
        }
        PaperStyle::IsoGraph => {
            steps(row, height - 1.0, row).for_each(|y| line(0.0, y, width, y));
            // Diagonals that enter through the top edge, extended to the left and right to cover the whole page.
            let run = height / 3f32.sqrt();
            let first = -(run / SQUARE).ceil() * SQUARE;
            for x in steps(first, width + run, SQUARE) {
                line(x, 0.0, x + run, height);
                line(x, 0.0, x - run, height);
            }
            gray
        }
        PaperStyle::Dotted => {
            for y in steps(SQUARE, height - 1.0, SQUARE) {
                steps(SQUARE, width - 1.0, SQUARE).for_each(|x| dots.push_circle(x, y, DOT_RADIUS));
            }
            gray
        }
        PaperStyle::IsoDotted => {
            for (index, y) in steps(row, height - 1.0, row).enumerate() {
                let offset = if index % 2 == 0 { SQUARE / 2.0 } else { SQUARE };
                steps(offset, width - 1.0, SQUARE).for_each(|x| dots.push_circle(x, y, DOT_RADIUS));
            }
            gray
        }
        PaperStyle::Staves => {
            let staff = 4.0 * STAFF_LINE_SPACING;
            for top in steps(HEADER, height - FOOTER - staff, staff + STAFF_SPACING) {
                for i in 0..5 {
                    let y = top + i as f32 * STAFF_LINE_SPACING;
                    line(STAFF_MARGIN, y, width - STAFF_MARGIN, y);
                }
            }
            pick(0x000000, 0xffffff)
        }
    };

    let pattern = |path: PathBuilder, color, filled| {
        path.finish().map(|path| Pattern {
            path,
            color,
            filled,
        })
    };
    let mut patterns = vec![pattern(dots, color, true), pattern(lines, color, false)];
    if style == PaperStyle::Lined {
        let mut margin = PathBuilder::new();
        margin.move_to(LINED_MARGIN, 0.0);
        margin.line_to(LINED_MARGIN, height);
        patterns.push(pattern(margin, pick(0xff0080, 0x220080), false));
    }
    patterns.into_iter().flatten().collect()
}

pub(crate) fn draw(
    target: &mut Pixmap,
    style: PaperStyle,
    paper: Color,
    width: f32,
    height: f32,
    view: View,
) {
    let (line_width, opacity) = visible_width(LINE_WIDTH, view.scale);
    let stroke = Stroke {
        width: line_width,
        ..Stroke::default()
    };
    for pattern in patterns(style, paper, width, height) {
        let color = pattern.color;
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color_rgba8(color.r, color.g, color.b, 255);
        if pattern.filled {
            let transform = view.transform();
            target.fill_path(&pattern.path, &paint, FillRule::Winding, transform, None);
        } else {
            paint.shader.apply_opacity(opacity);
            draw_line(target, &pattern.path, &paint, &stroke, view);
        }
    }
}
