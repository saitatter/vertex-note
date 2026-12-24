// SPDX-License-Identifier: AGPL-3.0-or-later
//! Removes the steps from strokes that were written with whole pixels.
//!
//! Mice only report whole pixels, which becomes visible when zooming in later. Every point moves to a
//! curve that fits its surroundings, but never by more than what was not visible while writing. Thus,
//! small letters and corners keep their shape.

use vertex_xopp::Stroke;

/// Everything here is in pixels of the zoom that was used for writing.
const TOLERANCE: f64 = 0.75;
/// How far the surroundings reach: the deviation of a normal distribution.
const REACH: f64 = 4.0;
const ROUNDS: usize = 2;
/// Length of the lines that the curve between two points consists of.
const STEP: f64 = 2.0;
const MAX_STEPS: f64 = 16.0;

type Point = [f64; 2];

fn distance(a: Point, b: Point) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// `pixel` is the size of a pixel on the page.
pub fn smooth(stroke: &mut Stroke, pixel: f64) {
    if stroke.points.len() < 3 || pixel <= 0.0 || !pixel.is_finite() {
        return;
    }
    let written = stroke.points.clone();
    for _ in 0..ROUNDS {
        stroke.points = fitted(&stroke.points, &written, pixel);
    }
    refine(stroke, STEP * pixel);
}

/// Moves each point to the parabola through its surroundings.
fn fitted(points: &[Point], written: &[Point], pixel: f64) -> Vec<Point> {
    let mut along = vec![0.0; points.len()];
    for i in 1..points.len() {
        along[i] = along[i - 1] + distance(points[i - 1], points[i]);
    }
    let reach = REACH * pixel;
    let last = points.len() - 1;
    let mut result = points.to_vec();
    for i in 1..last {
        // Sums of the powers of the distance, alone and with each coordinate.
        let mut powers = [0.0; 5];
        let mut sums = [[0.0; 3]; 2];
        let mut add = |j: usize| {
            let at = (along[j] - along[i]) / reach;
            if at.abs() > 3.0 {
                return false;
            }
            // Slow writing must not count more than fast writing.
            let share = along[(j + 1).min(last)] - along[j.saturating_sub(1)];
            let mut factor = share / reach * (-at * at / 2.0).exp();
            for power in 0..5 {
                powers[power] += factor;
                if power < 3 {
                    sums[0][power] += factor * points[j][0];
                    sums[1][power] += factor * points[j][1];
                }
                factor *= at;
            }
            true
        };
        let _ = (0..=i).rev().all(&mut add);
        let _ = (i + 1..=last).all(&mut add);
        let [Some(x), Some(y)] = sums.map(|sums| middle(powers, sums)) else {
            continue;
        };
        let from = written[i];
        let moved = distance(from, [x, y]);
        let part = (TOLERANCE * pixel / moved.max(f64::MIN_POSITIVE)).min(1.0);
        result[i] = [
            from[0] + (x - from[0]) * part,
            from[1] + (y - from[1]) * part,
        ];
    }
    result
}

/// Value at zero of the parabola with the least squares.
fn middle(p: [f64; 5], s: [f64; 3]) -> Option<f64> {
    let minors = [
        p[2] * p[4] - p[3] * p[3],
        p[1] * p[4] - p[2] * p[3],
        p[1] * p[3] - p[2] * p[2],
    ];
    let determinant = p[0] * minors[0] - p[1] * minors[1] + p[2] * minors[2];
    // Too few points for a parabola.
    if determinant <= 1e-9 * p[0].powi(3) {
        return None;
    }
    Some((s[0] * minors[0] - s[1] * minors[1] + s[2] * minors[2]) / determinant)
}

/// Replaces long lines by curves through the same points.
fn refine(stroke: &mut Stroke, step: f64) {
    let points = std::mem::take(&mut stroke.points);
    let widths = std::mem::take(&mut stroke.widths);
    let direction = |i: usize| -> Point {
        let towards = |a: Point, b: Point| {
            let length = distance(a, b).max(f64::MIN_POSITIVE);
            [(b[0] - a[0]) / length, (b[1] - a[1]) / length]
        };
        let before = i.checked_sub(1).map(|p| (points[p], points[i]));
        let after = points.get(i + 1).map(|next| (points[i], *next));
        match (before, after) {
            (Some(before), Some(after)) => {
                let (a, b) = (distance(before.0, before.1), distance(after.0, after.1));
                let (d, e) = (towards(before.0, before.1), towards(after.0, after.1));
                let total = (a + b).max(f64::MIN_POSITIVE);
                // The closer neighbor counts more.
                [0, 1].map(|k| (d[k] * b + e[k] * a) / total)
            }
            (Some((a, b)), None) | (None, Some((a, b))) => towards(a, b),
            (None, None) => [0.0; 2],
        }
    };
    stroke.points.push(points[0]);
    for (i, pair) in points.windows(2).enumerate() {
        let length = distance(pair[0], pair[1]);
        let steps = (length / step).ceil().clamp(1.0, MAX_STEPS);
        let (start, end) = (direction(i), direction(i + 1));
        for index in 1..=steps as usize {
            let t = index as f64 / steps;
            let (square, cube) = (t * t, t * t * t);
            let point = [0, 1].map(|k| {
                (2.0 * cube - 3.0 * square + 1.0) * pair[0][k]
                    + (cube - 2.0 * square + t) * length * start[k]
                    + (3.0 * square - 2.0 * cube) * pair[1][k]
                    + (cube - square) * length * end[k]
            });
            stroke.points.push(point);
            stroke.widths.extend(widths.get(i));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a curve with a device that only knows whole pixels.
    fn written(count: usize, curve: impl Fn(f64) -> Point) -> Stroke {
        let points = (0..=count).map(|i| curve(i as f64 / count as f64).map(f64::round));
        let mut points: Vec<_> = points.collect();
        points.dedup();
        Stroke {
            points,
            ..Stroke::default()
        }
    }

    /// How much the direction changes in total.
    fn turning(points: &[Point]) -> f64 {
        let turns = points.windows(3).map(|p| {
            let angle = |a: Point, b: Point| (b[1] - a[1]).atan2(b[0] - a[0]);
            let turn = angle(p[1], p[2]) - angle(p[0], p[1]);
            turn.sin().atan2(turn.cos()).abs()
        });
        turns.sum()
    }

    fn farthest(points: &[Point], curve: impl Fn(f64) -> Point) -> f64 {
        let curve: Vec<_> = (0..=4000).map(|i| curve(f64::from(i) / 4000.0)).collect();
        let closest = |p: &Point| {
            curve
                .iter()
                .map(|c| distance(*p, *c))
                .fold(f64::MAX, f64::min)
        };
        points.iter().map(closest).fold(0.0, f64::max)
    }

    #[test]
    fn steps_of_pixels_disappear() {
        let line = |t: f64| [320.0 * t, 42.0 * t];
        let mut stroke = written(1000, line);
        assert!(turning(&stroke.points) > 50.0);
        smooth(&mut stroke, 1.0);
        assert!(turning(&stroke.points) < 2.0);
        assert!(farthest(&stroke.points, line) < 0.75);
    }

    #[test]
    fn small_letters_keep_their_shape() {
        let turns = 4.0 * std::f64::consts::TAU;
        let letters = |t: f64| {
            let (sin, cos) = (t * turns).sin_cos();
            [100.0 * t + 10.0 * cos, 12.0 * sin]
        };
        for count in [100, 1000] {
            let mut stroke = written(count, letters);
            let ends = [stroke.points[0], stroke.points[stroke.points.len() - 1]];
            smooth(&mut stroke, 1.0);
            assert!((turning(&stroke.points) - turns).abs() < 0.15 * turns);
            assert!(farthest(&stroke.points, letters) < 1.0);
            let points = &stroke.points;
            assert_eq!([points[0], points[points.len() - 1]], ends);
        }
    }

    #[test]
    fn corners_and_pressure_stay() {
        let points = (0..=20).map(|i| [f64::from(i) * 5.0, f64::from((i - 10_i32).abs()) * 10.0]);
        let mut stroke = Stroke {
            points: points.collect(),
            widths: (0..20).map(f64::from).collect(),
            ..Stroke::default()
        };
        smooth(&mut stroke, 0.5);
        assert_eq!(stroke.widths.len() + 1, stroke.points.len());
        assert!(stroke.widths.is_sorted());
        let lowest = stroke.points.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
        assert!(lowest.abs() < 1.0);

        let mut dot = Stroke {
            points: vec![[1.0, 1.0], [1.1, 1.0]],
            ..Stroke::default()
        };
        smooth(&mut dot, 1.0);
        assert_eq!(dot.points.len(), 2);
    }
}
