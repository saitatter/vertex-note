// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds out which shape a stroke is meant to be. Based on the shape recognizer of Xournal++, which was written by
//! Denis Auroux for Xournal.

use std::f64::consts::{FRAC_PI_2, TAU};

type Point = [f64; 2];

const MAX_SIDES: usize = 4;
/// How far the end may be from the line that is found, squared.
const LINE_DISTANCE: f64 = 15.0;
/// Determinants of the inertia are 0 for lines and 1 for circles.
const SIDE_MAX_DET: f64 = 0.045;
const LINE_MAX_DET: f64 = 0.015;
const CIRCLE_MIN_DET: f64 = 0.95;
const CIRCLE_MAX_SCORE: f64 = 0.10;
/// Lines that are almost horizontal or vertical are meant to be so.
const SLANT: f64 = 5.0 * TAU / 360.0;
const TRIANGLE_GAP: f64 = 0.3;
const RECTANGLE_ANGLE: f64 = 15.0 * TAU / 360.0;
const RECTANGLE_GAP: f64 = 0.2;

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Mass distribution along a line.
#[derive(Clone, Copy, Default)]
struct Inertia {
    mass: f64,
    sx: f64,
    sy: f64,
    sxx: f64,
    sxy: f64,
    syy: f64,
}

impl Inertia {
    fn of(points: &[Point]) -> Self {
        let mut inertia = Self::default();
        points
            .windows(2)
            .for_each(|pair| inertia.add(pair[0], pair[1], 1.0));
        inertia
    }

    fn add(&mut self, p: Point, q: Point, factor: f64) {
        let mass = factor * distance(p, q);
        self.mass += mass;
        self.sx += mass * p[0];
        self.sy += mass * p[1];
        self.sxx += mass * p[0] * p[0];
        self.sxy += mass * p[0] * p[1];
        self.syy += mass * p[1] * p[1];
    }

    fn center(&self) -> Point {
        [self.sx / self.mass, self.sy / self.mass]
    }

    fn tensor(&self) -> (f64, f64, f64) {
        if self.mass <= 0.0 {
            return (0.0, 0.0, 0.0);
        }
        let central = |s: f64, a: f64, b: f64| (s - a * b / self.mass) / self.mass;
        (
            central(self.sxx, self.sx, self.sx),
            central(self.sxy, self.sx, self.sy),
            central(self.syy, self.sy, self.sy),
        )
    }

    fn radius(&self) -> f64 {
        let (xx, _, yy) = self.tensor();
        (xx + yy).max(0.0).sqrt()
    }

    fn det(&self) -> f64 {
        let (xx, xy, yy) = self.tensor();
        if xx + yy <= 0.0 {
            return 0.0;
        }
        4.0 * (xx * yy - xy * xy) / (xx + yy) / (xx + yy)
    }
}

/// Splits the points into at most `sides` lines. `breaks` gets the end of each one.
fn find_sides(
    points: &[Point],
    start: usize,
    finish: usize,
    sides: usize,
    found: &mut Vec<(usize, Inertia)>,
) -> bool {
    if finish == start || sides == 0 {
        return false;
    }
    let sides = if finish - start < 5 { 1 } else { sides };
    let part = |k: usize| start + k * (finish - start) / sides;
    let Some((mut from, mut to, mut line)) = (0..sides).find_map(|k| {
        let (from, to) = (part(k), part(k + 1));
        let line = Inertia::of(&points[from..=to]);
        (line.det() < SIDE_MAX_DET).then_some((from, to, line))
    }) else {
        return false;
    };
    // Grow it as long as it remains straight.
    loop {
        let before = (from > start).then(|| {
            let mut grown = line;
            grown.add(points[from - 1], points[from], 1.0);
            grown
        });
        let after = (to < finish).then(|| {
            let mut grown = line;
            grown.add(points[to], points[to + 1], 1.0);
            grown
        });
        let det = |grown: &Option<Inertia>| grown.map_or(1.0, |grown| grown.det());
        let (det1, det2) = (det(&before), det(&after));
        match (before, after) {
            (Some(grown), _) if det1 < det2 && det1 < SIDE_MAX_DET => {
                (from, line) = (from - 1, grown)
            }
            (_, Some(grown)) if det2 < det1 && det2 < SIDE_MAX_DET => (to, line) = (to + 1, grown),
            _ => break,
        }
    }
    let count = found.len();
    if from > start {
        let rest = sides.saturating_sub(if to == finish { 1 } else { 2 });
        if !find_sides(points, start, from, rest, found) {
            return false;
        }
    }
    found.push((to, line));
    let used = found.len() - count;
    to >= finish || find_sides(points, to, finish, sides.saturating_sub(used), found)
}

/// Moves the corners to where the sides become straightest.
fn improve_corners(points: &[Point], sides: &mut [(usize, Inertia)]) {
    let cost = |a: &Inertia, b: &Inertia| a.det().powi(2) + b.det().powi(2);
    for i in 1..sides.len() {
        let first = if i > 1 { sides[i - 2].0 } else { 0 };
        let last = sides[i].0;
        for backward in [true, false] {
            let (mut a, mut b, mut corner) = (sides[i - 1].1, sides[i].1, sides[i - 1].0);
            let mut best = cost(&a, &b);
            let mut improved = false;
            while if backward {
                corner > first + 1
            } else {
                corner < last - 1
            } {
                let (p, q, next) = if backward {
                    (points[corner - 1], points[corner - 2], corner - 1)
                } else {
                    (points[corner], points[corner + 1], corner + 1)
                };
                let sign = if backward { -1.0 } else { 1.0 };
                a.add(p, q, sign);
                b.add(p, q, -sign);
                let new = cost(&a, &b);
                if new >= best {
                    break;
                }
                (best, corner, improved) = (new, next, true);
                (sides[i - 1], sides[i].1) = ((corner, a), b);
            }
            if improved {
                break;
            }
        }
    }
}

/// The straight line that fits best.
struct Side {
    center: Point,
    angle: f64,
    radius: f64,
    ends: [Point; 2],
}

impl Side {
    fn new(points: &[Point], inertia: &Inertia) -> Self {
        let center = inertia.center();
        let (xx, xy, yy) = inertia.tensor();
        let angle = (2.0 * xy).atan2(xx - yy) / 2.0;
        let (sin, cos) = angle.sin_cos();
        let along = points
            .iter()
            .map(|p| (p[0] - center[0]) * cos + (p[1] - center[1]) * sin);
        let (min, max) = along.fold((0f64, 0f64), |(min, max), l| (min.min(l), max.max(l)));
        Self {
            center,
            angle,
            radius: (3.0 * (xx + yy)).sqrt(),
            ends: [min, max].map(|l| [center[0] + l * cos, center[1] + l * sin]),
        }
    }

    fn intersection(&self, other: &Self) -> Point {
        let (dx, dy) = (
            other.center[0] - self.center[0],
            other.center[1] - self.center[1],
        );
        let (sin, cos) = other.angle.sin_cos();
        let t = (dx * sin - dy * cos) / (other.angle - self.angle).sin();
        [
            self.center[0] + t * self.angle.cos(),
            self.center[1] + t * self.angle.sin(),
        ]
    }
}

/// Lets every side point to the next one, and closes the outline. `None` if the gaps are too large.
fn close(sides: &mut [Side], gap: f64) -> Option<()> {
    let count = sides.len();
    for i in 0..count {
        let next = sides[(i + 1) % count].ends;
        let near = |p: Point| distance(p, next[0]).min(distance(p, next[1]));
        if near(sides[i].ends[0]) < near(sides[i].ends[1]) {
            sides[i].ends.reverse();
        }
    }
    (0..count)
        .all(|i| {
            let (a, b) = (&sides[i], &sides[(i + 1) % count]);
            distance(a.ends[1], b.ends[0]) <= gap * (a.radius + b.radius)
        })
        .then_some(())
}

fn corners(sides: &[Side]) -> Vec<Point> {
    let count = sides.len();
    (0..=count)
        .map(|i| sides[i % count].intersection(&sides[(i + 1) % count]))
        .collect()
}

fn triangle(sides: &mut [Side]) -> Option<Vec<Point>> {
    close(sides, TRIANGLE_GAP)?;
    Some(corners(sides))
}

fn rectangle(sides: &mut [Side]) -> Option<Vec<Point>> {
    let mut angle = 0.0;
    for i in 0..4 {
        let (a, b) = (sides[i].angle, sides[(i + 1) % 4].angle);
        if ((a - b).abs() - FRAC_PI_2).abs() > RECTANGLE_ANGLE {
            return None;
        }
        let turn = (i + 1) as f64 * FRAC_PI_2;
        angle += a + if b > a { turn } else { -turn };
    }
    close(sides, RECTANGLE_GAP)?;
    angle /= 4.0;
    if angle.abs() < SLANT {
        angle = 0.0;
    }
    if angle.abs() > FRAC_PI_2 - SLANT {
        angle = FRAC_PI_2;
    }
    for (i, side) in sides.iter_mut().enumerate() {
        side.angle = angle + i as f64 * FRAC_PI_2;
    }
    Some(corners(sides))
}

fn line(points: &[Point], side: &Side) -> Vec<Point> {
    let [mut p, mut q] = side.ends;
    if side.angle.abs() < SLANT {
        (p[1], q[1]) = (side.center[1], side.center[1]);
    } else if side.angle.abs() > FRAC_PI_2 - SLANT {
        (p[0], q[0]) = (side.center[0], side.center[0]);
    } else {
        let last = points[points.len() - 1];
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let area = dy * (last[0] - p[0]) - dx * (last[1] - p[1]);
        if area * area / (dx * dx + dy * dy) >= LINE_DISTANCE {
            return vec![points[0], last];
        }
    }
    // In the direction it was drawn.
    if distance(points[0], q) < distance(points[0], p) {
        return vec![q, p];
    }
    vec![p, q]
}

fn circle(points: &[Point]) -> Option<Vec<Point>> {
    let inertia = Inertia::of(points);
    let (center, radius) = (inertia.center(), inertia.radius());
    if inertia.det() <= CIRCLE_MIN_DET || radius == 0.0 {
        return None;
    }
    let deviation: f64 = points
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]) * (distance(pair[0], center) - radius).abs())
        .sum();
    if deviation / (inertia.mass * radius) >= CIRCLE_MAX_SCORE {
        return None;
    }
    let count = ((2.0 * radius) as usize).max(24);
    let points = (0..=count).map(|i| {
        let (sin, cos) = (TAU * (i % count) as f64 / count as f64).sin_cos();
        [center[0] + radius * cos, center[1] + radius * sin]
    });
    Some(points.collect())
}

/// The line, triangle, rectangle, or circle that was meant by a stroke. Those smaller than `min_size` are handwriting.
pub fn recognize(points: &[Point], min_size: f64) -> Option<Vec<Point>> {
    let range = |axis: usize| {
        let values = points.iter().map(move |p| p[axis]);
        let limits = (f64::INFINITY, f64::NEG_INFINITY);
        let (min, max) = values.fold(limits, |(min, max), v| (min.min(v), max.max(v)));
        max - min
    };
    if points.len() < 3 || range(0).hypot(range(1)) < min_size {
        return None;
    }
    let mut found = vec![];
    if find_sides(points, 0, points.len() - 1, MAX_SIDES, &mut found) {
        improve_corners(points, &mut found);
        let mut start = 0;
        let mut sides: Vec<_> = found
            .iter()
            .map(|(end, inertia)| {
                let side = Side::new(&points[start..=*end], inertia);
                start = *end;
                side
            })
            .collect();
        let shape = match sides.len() {
            1 if found[0].1.det() < LINE_MAX_DET => Some(line(points, &sides[0])),
            3 => triangle(&mut sides),
            4 => rectangle(&mut sides),
            _ => None,
        };
        if shape.is_some() {
            return shape;
        }
    }
    circle(points)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws along the corners with a trembling hand.
    fn drawn(corners: &[Point]) -> Vec<Point> {
        let mut points = vec![];
        for pair in corners.windows(2) {
            for i in 0..20 {
                let t = f64::from(i) / 20.0;
                let tremble = (points.len() as f64 * 1.7).sin();
                points.push([
                    pair[0][0] + (pair[1][0] - pair[0][0]) * t + tremble,
                    pair[0][1] + (pair[1][1] - pair[0][1]) * t - tremble,
                ]);
            }
        }
        points.extend(corners.last());
        points
    }

    fn assert_near(points: &[Point], expected: &[Point]) {
        assert_eq!(points.len(), expected.len(), "{points:?}");
        for corner in expected {
            let near = points.iter().any(|p| distance(*p, *corner) < 8.0);
            assert!(near, "{corner:?} is missing in {points:?}");
        }
    }

    #[test]
    fn straight_shapes() {
        let line = recognize(&drawn(&[[300.0, 52.0], [100.0, 50.0]]), 40.0).unwrap();
        assert_near(&line, &[[300.0, 50.0], [100.0, 50.0]]);
        assert!(line[0][1] == line[1][1] && line[0][0] > line[1][0]);

        let corners = [
            [100.0, 100.0],
            [300.0, 110.0],
            [190.0, 280.0],
            [100.0, 100.0],
        ];
        let triangle = recognize(&drawn(&corners), 40.0).unwrap();
        assert_near(&triangle, &corners);

        let corners = [
            [100.0, 100.0],
            [300.0, 103.0],
            [300.0, 250.0],
            [100.0, 247.0],
            [100.0, 100.0],
        ];
        let rectangle = recognize(&drawn(&corners), 40.0).unwrap();
        assert_near(&rectangle, &corners);
        assert!(
            (rectangle[0][1] - rectangle[1][1]).abs() < 1e-9
                || (rectangle[0][0] - rectangle[1][0]).abs() < 1e-9
        );
    }

    #[test]
    fn circles_and_handwriting() {
        let ring = |rx: f64, ry: f64| -> Vec<_> {
            let angles = (0..=60).map(|i| f64::from(i) * TAU / 60.0);
            angles
                .map(|a| [200.0 + rx * a.cos(), 200.0 + ry * a.sin()])
                .collect()
        };
        let circle = recognize(&ring(50.0, 48.0), 40.0).unwrap();
        assert_eq!(circle.first(), circle.last());
        for p in circle {
            assert!((distance(p, [200.0, 200.0]) - 49.0).abs() < 2.0);
        }
        assert!(recognize(&ring(50.0, 20.0), 40.0).is_none());
        assert!(recognize(&ring(5.0, 5.0), 40.0).is_none());
        let waves: Vec<_> = (0..200)
            .map(|i| [f64::from(i), 30.0 * (f64::from(i) / 6.0).sin()])
            .collect();
        assert!(recognize(&waves, 40.0).is_none());
    }
}
