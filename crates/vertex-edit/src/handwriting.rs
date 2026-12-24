// SPDX-License-Identifier: AGPL-3.0-or-later
//! Puts text in the place of the strokes it was read from.

use std::sync::Arc;

use vertex_render::TextRenderer;
use vertex_xopp::{Element, Rect, Stroke, Text};

/// A word that was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    /// Indices of the strokes it consists of.
    pub strokes: Vec<usize>,
}

/// Heights above and below the base line, relative to the size of the font.
const SMALL: f64 = 0.52;
const TALL: f64 = 0.72;
const DEEP: f64 = 0.21;
/// Words that are farther apart, relative to the size of the font, are different texts.
const GAP: f64 = 4.0;

struct Placed {
    text: String,
    rect: Rect,
    /// `None` for words that say nothing about it, such as a dash.
    size: Option<f64>,
    base: f64,
}

/// How far letters reach up and down. `None` if there are only marks.
fn reach(text: &str) -> Option<(f64, f64)> {
    let mut known = text
        .chars()
        .filter(|letter| letter.is_alphanumeric())
        .peekable();
    known.peek()?;
    let (mut up, mut down) = (SMALL, 0.0);
    for letter in known {
        if !"acegmnopqrsuvwxyz".contains(letter) {
            up = TALL;
        }
        if "gjpqyșț".contains(letter) {
            down = DEEP;
        }
    }
    Some((up, down))
}

fn bounds<'a>(strokes: impl Iterator<Item = &'a Stroke>) -> Option<Rect> {
    let mut points = strokes.flat_map(|stroke| &stroke.points);
    let [x, y] = *points.next()?;
    let first = Rect {
        left: x,
        top: y,
        right: x,
        bottom: y,
    };
    Some(points.fold(first, |rect, [x, y]| Rect {
        left: rect.left.min(*x),
        top: rect.top.min(*y),
        right: rect.right.max(*x),
        bottom: rect.bottom.max(*y),
    }))
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// Words next to each other become one text. `strokes` are those that the words refer to.
pub(crate) fn texts(
    words: &[Word],
    strokes: &[Arc<Element>],
    font: &str,
    renderer: &mut TextRenderer,
) -> Vec<Text> {
    let stroke = |index: &usize| match strokes.get(*index).map(|element| &**element) {
        Some(Element::Stroke(stroke)) => Some(stroke),
        _ => None,
    };
    let mut lines: Vec<(Vec<Placed>, &Stroke)> = vec![];
    for word in words {
        let own: Vec<_> = word.strokes.iter().filter_map(stroke).collect();
        let (Some(first), Some(rect)) = (own.first(), bounds(own.iter().copied())) else {
            continue;
        };
        let height = rect.bottom - rect.top;
        let reach = reach(&word.text);
        let size = reach.map(|(up, down)| height / (up + down));
        let down = reach.map_or(0.0, |(_, down)| down);
        let placed = Placed {
            text: word.text.clone(),
            rect,
            size,
            base: rect.bottom - down * size.unwrap_or(0.0),
        };
        let line = lines.last_mut().filter(|(line, _)| {
            let last = &line[line.len() - 1];
            let size = size
                .or(last.size)
                .unwrap_or(height)
                .max(last.size.unwrap_or(0.0));
            let middle = (rect.top + rect.bottom) / 2.0;
            let level =
                (last.rect.top - 0.2 * size..=last.rect.bottom + 0.2 * size).contains(&middle);
            let gap = rect.left - last.rect.right;
            level && rect.left > last.rect.left && gap < GAP * size
        });
        match line {
            Some((line, _)) => line.push(placed),
            None => lines.push((vec![placed], first)),
        }
    }
    let texts = lines.into_iter().map(|(line, first)| {
        let words: Vec<_> = line.iter().map(|word| word.text.as_str()).collect();
        let known = || line.iter().filter(|word| word.size.is_some());
        let size = median(known().filter_map(|word| word.size).collect());
        let base = median(known().map(|word| word.base).collect());
        let mut text = Text {
            text: words.join(" "),
            font: font.to_owned(),
            size: size.unwrap_or(12.0).round().clamp(4.0, 400.0),
            x: line[0].rect.left,
            y: 0.0,
            color: first.color,
            audio: first.audio.clone(),
        };
        let own = renderer.base_lines(&text).first().copied().unwrap_or(0.0);
        text.y = base.unwrap_or(line[0].rect.bottom) - own;
        text
    });
    texts.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxes(rects: &[[f64; 4]]) -> Vec<Arc<Element>> {
        let stroke = |[left, top, right, bottom]: &[f64; 4]| {
            Arc::new(Element::Stroke(Stroke {
                points: vec![[*left, *top], [*right, *bottom]],
                ..Stroke::default()
            }))
        };
        rects.iter().map(stroke).collect()
    }

    fn words(texts: &[&str]) -> Vec<Word> {
        let word = |(index, text): (usize, &&str)| Word {
            text: (*text).to_owned(),
            strokes: vec![index],
        };
        texts.iter().enumerate().map(word).collect()
    }

    #[test]
    fn words_become_lines_of_the_same_size() {
        let strokes = boxes(&[
            [10.0, 100.0, 40.0, 114.4],
            [50.0, 104.0, 80.0, 118.6],
            [10.0, 130.0, 40.0, 144.4],
            [300.0, 130.0, 330.0, 144.4],
        ]);
        let mut renderer = TextRenderer::new();
        let words = words(&["Hat", "gap", "107", "42"]);
        let texts = texts(&words, &strokes, "Sans", &mut renderer);
        let lines: Vec<_> = texts.iter().map(|text| text.text.as_str()).collect();
        assert_eq!(lines, ["Hat gap", "107", "42"]);
        for (text, base) in texts.iter().zip([114.4, 144.4, 144.4]) {
            assert_eq!(text.size, 20.0);
            let own = renderer.base_lines(text)[0];
            assert!((own - base).abs() < 0.1, "{own} instead of {base}");
        }
        assert_eq!((texts[1].x, texts[2].x), (10.0, 300.0));
    }

    #[test]
    fn marks_do_not_decide_about_the_size() {
        let strokes = boxes(&[
            [0.0, 0.0, 5.0, 14.4],
            [10.0, 8.0, 14.0, 8.5],
            [20.0, 0.0, 25.0, 14.4],
        ]);
        let words = words(&["3", "-", "2"]);
        let texts = texts(&words, &strokes, "Sans", &mut TextRenderer::new());
        assert_eq!(texts.len(), 1);
        assert_eq!((texts[0].text.as_str(), texts[0].size), ("3 - 2", 20.0));
    }
}
