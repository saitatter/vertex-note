// SPDX-License-Identifier: AGPL-3.0-or-later
//! Cuts strokes where the eraser went.

use vertex_geometry::{Vec2, distance_to_segment};
use vertex_xopp::Stroke;

/// Shorter pieces are not worth to be kept, in page units.
const MIN_LENGTH: f64 = 0.05;

/// Position along a stroke: the number of a segment, plus the part of it.
type Along = f64;

/// The part of a segment that is within `reach` of the path of the eraser.
fn covered(a: Vec2, b: Vec2, eraser: [Vec2; 2], reach: f64) -> Option<(f64, f64)> {
    // The distance from a line is convex, so there is a single minimum.
    let distance = |t: f64| distance_to_segment(a.lerp(b, t), eraser[0], eraser[1]);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let third = (high - low) / 3.0;
        if distance(low + third) < distance(high - third) {
            high -= third;
        } else {
            low += third;
        }
    }
    let nearest = f64::midpoint(low, high);
    if distance(nearest) > reach {
        return None;
    }
    let border = |mut outside: f64| {
        if distance(outside) <= reach {
            return outside;
        }
        let mut inside = nearest;
        for _ in 0..40 {
            let middle = f64::midpoint(inside, outside);
            if distance(middle) > reach {
                outside = middle;
            } else {
                inside = middle;
            }
        }
        outside
    };
    Some((border(0.0), border(1.0)))
}

/// The part of a stroke between two positions.
fn section(stroke: &Stroke, from: Along, to: Along) -> Stroke {
    let at = |along: Along| {
        let index = (along as usize).min(stroke.points.len() - 2);
        let t = along - index as f64;
        let ([ax, ay], [bx, by]) = (stroke.points[index], stroke.points[index + 1]);
        [ax + (bx - ax) * t, ay + (by - ay) * t]
    };
    let (first, last) = (from as usize, to.ceil() as usize);
    let mut points = vec![at(from)];
    points.extend(&stroke.points[first + 1..last]);
    points.push(at(to));
    let widths = stroke.widths.get(first..last);
    Stroke {
        points,
        widths: widths.unwrap_or_default().to_vec(),
        ..stroke.clone()
    }
}

/// What is left of a stroke after an eraser of some radius moved along a line. `None` if it was not touched.
pub fn cut(stroke: &Stroke, eraser: [[f64; 2]; 2], radius: f64) -> Option<Vec<Stroke>> {
    let point = |[x, y]: [f64; 2]| Vec2::new(x, y);
    let eraser = eraser.map(point);
    let mut left = vec![];
    let mut start = 0.0;
    let mut touched = false;
    for (index, pair) in stroke.points.windows(2).enumerate() {
        let width = stroke.widths.get(index).unwrap_or(&stroke.width);
        let reach = radius + width / 2.0;
        let (a, b) = (point(pair[0]), point(pair[1]));
        let far = |a: f64, b: f64, c: f64, d: f64| {
            a.min(b) > c.max(d) + reach || a.max(b) < c.min(d) - reach
        };
        if far(a.x, b.x, eraser[0].x, eraser[1].x) || far(a.y, b.y, eraser[0].y, eraser[1].y) {
            continue;
        }
        if let Some((from, to)) = covered(a, b, eraser, reach) {
            touched = true;
            left.push((start, index as f64 + from));
            start = index as f64 + to;
        }
    }
    if !touched {
        return None;
    }
    let end = (stroke.points.len() - 1) as f64;
    left.push((start, end));
    let closed = stroke.points.len() > 2 && stroke.points.first() == stroke.points.last();
    let length = |stroke: &Stroke| -> f64 {
        let pairs = stroke.points.windows(2);
        pairs.map(|p| point(p[0]).distance(point(p[1]))).sum()
    };
    let mut pieces: Vec<_> = left
        .into_iter()
        .filter(|(from, to)| from < to)
        .map(|(from, to)| (from, to, section(stroke, from, to)))
        .collect();
    // Outlines have no beginning, so that is no reason to leave two pieces.
    if closed && pieces.len() > 1 && pieces[0].0 == 0.0 && pieces[pieces.len() - 1].1 == end {
        let (_, to, first) = pieces.remove(0);
        if let Some(last) = pieces.last_mut() {
            last.1 = to;
            last.2.points.extend(&first.points[1..]);
            last.2.widths.extend(&first.widths);
        }
    }
    let pieces = pieces.into_iter().map(|(.., piece)| piece);
    Some(pieces.filter(|piece| length(piece) > MIN_LENGTH).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(xs: &[f64]) -> Stroke {
        Stroke {
            width: 2.0,
            points: xs.iter().map(|x| [*x, 0.0]).collect(),
            ..Stroke::default()
        }
    }

    fn ends(strokes: &[Stroke]) -> Vec<(f64, f64)> {
        let round = |x: f64| (x * 1000.0).round() / 1000.0;
        strokes
            .iter()
            .map(|s| {
                (
                    round(s.points[0][0]),
                    round(s.points[s.points.len() - 1][0]),
                )
            })
            .collect()
    }

    #[test]
    fn strokes_are_cut_at_the_border_of_the_eraser() {
        let stroke = line(&[0.0, 10.0, 20.0, 30.0]);
        let at = |x: f64| cut(&stroke, [[x, 0.0]; 2], 3.0);
        assert_eq!(ends(&at(15.0).unwrap()), [(0.0, 11.0), (19.0, 30.0)]);
        assert_eq!(ends(&at(10.0).unwrap()), [(0.0, 6.0), (14.0, 30.0)]);
        assert_eq!(ends(&at(-1.0).unwrap()), [(3.0, 30.0)]);
        assert!(at(35.0).is_none());
        assert!(cut(&stroke, [[15.0, 5.0]; 2], 3.0).is_none());
        // Moved fast across it.
        let across = cut(&stroke, [[15.0, -50.0], [15.0, 50.0]], 3.0).unwrap();
        assert_eq!(ends(&across), [(0.0, 11.0), (19.0, 30.0)]);
        let along = cut(&stroke, [[-5.0, 0.0], [50.0, 0.0]], 3.0).unwrap();
        assert!(along.is_empty());
    }

    #[test]
    fn every_segment_keeps_its_width() {
        let mut stroke = line(&[0.0, 10.0, 20.0, 30.0]);
        stroke.widths = vec![1.0, 2.0, 3.0];
        let pieces = cut(&stroke, [[15.0, 0.0]; 2], 1.0).unwrap();
        assert_eq!(pieces[0].widths, [1.0, 2.0]);
        assert_eq!(pieces[1].widths, [2.0, 3.0]);
        assert!(pieces.iter().all(|p| p.points.len() == p.widths.len() + 1));
    }

    #[test]
    fn closed_strokes_leave_one_piece() {
        let mut stroke = line(&[]);
        stroke.points = vec![[0.0, 0.0], [9.0, 0.0], [9.0, 9.0], [0.0, 9.0], [0.0, 0.0]];
        let pieces = cut(&stroke, [[9.0, 5.0]; 2], 1.0).unwrap();
        assert_eq!((pieces.len(), pieces[0].points.len()), (1, 6));
    }
}
