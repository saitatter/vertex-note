// SPDX-License-Identifier: GPL-3.0-or-later
//! Outlines of the shapes that are drawn as strokes. The ellipse and the arrow are based on the tools of Xournal++.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_3, FRAC_PI_6};

pub type Points = Vec<[f64; 2]>;

/// Fits into the rectangle between two points.
pub fn ellipse([x1, y1]: [f64; 2], [x2, y2]: [f64; 2]) -> Points {
    let (rx, ry) = ((x2 - x1).abs() / 2.0, (y2 - y1).abs() / 2.0);
    let (cx, cy) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
    let count = (5.0 + 0.3 * (rx + ry)).ceil() as usize;
    let quarter: Vec<_> = (0..=count)
        .map(|i| {
            if i == count {
                return (0.0, ry);
            }
            // Between equal angles and equal steps of the parameter, for even distances.
            let angle = FRAC_PI_2 * i as f64 / count as f64;
            let angle = 0.25 * (ry * angle.sin()).atan2(rx * angle.cos()) + 0.75 * angle;
            (rx * angle.cos(), ry * angle.sin())
        })
        .collect();
    let forward = |sx: f64, sy: f64| {
        let points = quarter[..count].iter();
        points.map(move |(x, y)| [cx + sx * x, cy + sy * y])
    };
    let backward = |sx: f64, sy: f64| {
        let points = quarter[1..].iter().rev();
        points.map(move |(x, y)| [cx + sx * x, cy + sy * y])
    };
    let mut points: Points = forward(1.0, 1.0)
        .chain(backward(-1.0, 1.0))
        .chain(forward(-1.0, -1.0))
        .chain(backward(1.0, -1.0))
        .collect();
    points.push(points[0]);
    points
}

/// The size of the head depends on the width of the line, unless the arrow is short.
pub fn arrow(start: [f64; 2], end: [f64; 2], width: f64, both: bool) -> Points {
    let length = (end[0] - start[0]).hypot(end[1] - start[1]);
    if length <= 1e-4 {
        return vec![start, end];
    }
    let width = width.max(0.5);
    let slimness = length / width;
    let longest = if both { 0.5 } else { 0.8 };
    let (size, spread) = if slimness >= 7.0 / 0.4 {
        (7.0 * width, FRAC_PI_6)
    } else if slimness >= 1.6 / 0.4 {
        (0.4 * length, FRAC_PI_6)
    } else if slimness >= 1.6 / longest {
        let t = (slimness - 1.6 / 0.4) / (1.6 / longest - 1.6 / 0.4);
        let spread = (1.0 + t) * FRAC_PI_6;
        (1.6 * width * FRAC_PI_6.sin() / spread.sin(), spread)
    } else {
        let size = longest * length * FRAC_PI_6.sin() / FRAC_PI_3.sin();
        (size, FRAC_PI_3)
    };
    let angle = (end[1] - start[1]).atan2(end[0] - start[0]);
    let head = |[x, y]: [f64; 2], size: f64| {
        let side = |angle: f64| [x + size * angle.cos(), y + size * angle.sin()];
        [side(angle + spread), [x, y], side(angle - spread), [x, y]]
    };
    let mut points = vec![start];
    if both {
        points.extend(head(start, size));
    }
    points.push(end);
    points.extend(head(end, -size));
    points
}

/// The two axes of a diagram.
pub fn axes([x1, y1]: [f64; 2], [x2, y2]: [f64; 2]) -> Points {
    vec![[x1, y1], [x1, y2], [x2, y2]]
}

/// A smooth curve through all points.
pub fn spline(knots: &[[f64; 2]]) -> Points {
    if knots.len() <= 2 {
        return knots.to_vec();
    }
    let knot = |i: usize| knots[i.min(knots.len() - 1)];
    let mut points = vec![knots[0]];
    for i in 0..knots.len() - 1 {
        let (before, a, b, after) = (knot(i.saturating_sub(1)), knot(i), knot(i + 1), knot(i + 2));
        let control = |p: [f64; 2], from: [f64; 2], to: [f64; 2]| {
            [
                p[0] + (to[0] - from[0]) / 6.0,
                p[1] + (to[1] - from[1]) / 6.0,
            ]
        };
        flatten(
            [a, control(a, before, b), control(b, after, a), b],
            8,
            &mut points,
        );
    }
    points
}

/// Adds everything but the first point of a Bézier curve.
fn flatten([a, b, c, d]: [[f64; 2]; 4], depth: usize, points: &mut Points) {
    let distance = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    let chord = distance(a, d);
    let detour = distance(a, b) + distance(b, c) + distance(c, d);
    if depth == 0 || chord < 0.3 || detour < 1.0001 * chord {
        return points.push(d);
    }
    let middle = |p: [f64; 2], q: [f64; 2]| [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
    let (ab, bc, cd) = (middle(a, b), middle(b, c), middle(c, d));
    let (abc, bcd) = (middle(ab, bc), middle(bc, cd));
    let center = middle(abc, bcd);
    flatten([a, ab, abc, center], depth - 1, points);
    flatten([center, bcd, cd, d], depth - 1, points);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ellipses_are_closed_and_even() {
        let points = ellipse([30.0, 10.0], [10.0, 20.0]);
        assert_eq!(points.first(), points.last());
        for [x, y] in &points {
            let distance = ((x - 20.0) / 10.0).powi(2) + ((y - 15.0) / 5.0).powi(2);
            assert!((distance - 1.0).abs() < 1e-9);
        }
        let steps = points.windows(2);
        let steps = steps.map(|p| (p[0][0] - p[1][0]).hypot(p[0][1] - p[1][1]));
        assert!(steps.into_iter().all(|step| step > 0.1 && step < 3.0));
    }

    #[test]
    fn arrows_point_at_their_end() {
        let points = arrow([0.0, 0.0], [100.0, 0.0], 1.0, false);
        assert_eq!((points.len(), points[1]), (6, [100.0, 0.0]));
        assert!(points[2][0] < 95.0 && points[2][0] > 90.0);
        assert!((points[2][1] + points[4][1]).abs() < 1e-9);
        let short = arrow([0.0, 0.0], [2.0, 0.0], 5.0, true);
        assert_eq!(short.len(), 10);
        assert!(short.iter().all(|p| (-0.1..=2.1).contains(&p[0])));
    }

    #[test]
    fn splines_go_through_their_knots() {
        let knots = [[0.0, 0.0], [50.0, 80.0], [100.0, 0.0], [150.0, 0.0]];
        let points = spline(&knots);
        assert!(points.len() > 12);
        assert!(knots.iter().all(|knot| points.contains(knot)));
    }
}
