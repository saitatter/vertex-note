// SPDX-License-Identifier: AGPL-3.0-or-later
//! Moving, scaling, and rotating of elements.

use vertex_geometry::Vec2;
use vertex_xopp::{Color, Element, Rect};

/// Affine map of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Where the unit vectors go.
    x: Vec2,
    y: Vec2,
    offset: Vec2,
}

impl Default for Transform {
    fn default() -> Self {
        Self::moved([0.0, 0.0])
    }
}

impl Transform {
    pub fn moved([x, y]: [f64; 2]) -> Self {
        Self {
            x: Vec2::new(1.0, 0.0),
            y: Vec2::new(0.0, 1.0),
            offset: Vec2::new(x, y),
        }
    }

    fn around([x, y]: [f64; 2], map: Self) -> Self {
        Self::moved([-x, -y]).then(map).then(Self::moved([x, y]))
    }

    pub fn scaled(anchor: [f64; 2], x: f64, y: f64) -> Self {
        let map = Self {
            x: Vec2::new(x, 0.0),
            y: Vec2::new(0.0, y),
            offset: Vec2::default(),
        };
        Self::around(anchor, map)
    }

    /// Clockwise as seen on the page, in radians.
    pub fn rotated(center: [f64; 2], angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        let map = Self {
            x: Vec2::new(cos, sin),
            y: Vec2::new(-sin, cos),
            offset: Vec2::default(),
        };
        Self::around(center, map)
    }

    pub fn then(self, next: Self) -> Self {
        let turn = |v: Vec2| next.x * v.x + next.y * v.y;
        Self {
            x: turn(self.x),
            y: turn(self.y),
            offset: turn(self.offset) + next.offset,
        }
    }

    pub fn map(&self, p: Vec2) -> Vec2 {
        self.x * p.x + self.y * p.y + self.offset
    }

    pub fn apply(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let p = self.map(Vec2::new(x, y));
        [p.x, p.y]
    }

    /// Bounds of a transformed rectangle.
    pub fn rect(&self, rect: &Rect) -> Rect {
        bounds(corners(rect).map(|corner| self.apply(corner)))
    }

    /// Whether the transformations only differ by an offset.
    pub fn has_shape_of(&self, other: &Self) -> bool {
        const TOLERANCE: f64 = 1e-6;
        self.x.distance(other.x) < TOLERANCE && self.y.distance(other.y) < TOLERANCE
    }

    /// Where a rectangle that was transformed by this one would be after `other` instead. Rotations are ignored.
    pub fn carry(&self, other: &Self, rect: &Rect) -> Rect {
        let determinant = self.x.cross(self.y);
        if determinant.abs() < 1e-12 {
            return *rect;
        }
        let inverse = |p: Vec2| {
            let p = p - self.offset;
            Vec2::new(p.cross(self.y) / determinant, self.x.cross(p) / determinant)
        };
        let map = |[x, y]: [f64; 2]| {
            let p = other.map(inverse(Vec2::new(x, y)));
            [p.x, p.y]
        };
        bounds(corners(rect).map(map))
    }

    /// How much lengths grow on average.
    fn factor(&self) -> f64 {
        self.x.cross(self.y).abs().sqrt()
    }
}

fn bounds(corners: [[f64; 2]; 4]) -> Rect {
    let values = |axis: usize| corners.map(|corner| corner[axis]);
    let min = |axis| values(axis).into_iter().fold(f64::INFINITY, f64::min);
    let max = |axis| values(axis).into_iter().fold(f64::NEG_INFINITY, f64::max);
    Rect {
        left: min(0),
        top: min(1),
        right: max(0),
        bottom: max(1),
    }
}

pub fn corners(rect: &Rect) -> [[f64; 2]; 4] {
    let Rect {
        left,
        top,
        right,
        bottom,
    } = *rect;
    [[left, top], [right, top], [right, bottom], [left, bottom]]
}

/// What can be done to some elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Freedom {
    pub rotate: bool,
    /// Whether width and height can be changed independently.
    pub stretch: bool,
}

impl Freedom {
    pub fn of<'a>(elements: impl IntoIterator<Item = &'a Element>) -> Self {
        let all = Self {
            rotate: true,
            stretch: true,
        };
        elements.into_iter().fold(all, |freedom, element| {
            let (rotate, stretch) = match element {
                Element::Stroke(_) => (true, true),
                Element::Image(_) | Element::Tex(_) => (false, true),
                Element::Text(_) => (false, false),
                Element::Geometry(geometry) => {
                    let mut edges = geometry.object.edges().iter();
                    (true, !edges.any(|edge| edge.kind.is_circular()))
                }
            };
            Self {
                rotate: freedom.rotate && rotate,
                stretch: freedom.stretch && stretch,
            }
        })
    }
}

/// Mirroring is not supported. See [`Freedom`] for other limits.
pub fn transformed(element: &Element, transform: Transform) -> Element {
    let factor = transform.factor();
    let mut element = element.clone();
    match &mut element {
        Element::Stroke(stroke) => {
            for point in &mut stroke.points {
                *point = transform.apply(*point);
            }
            stroke.width *= factor;
            let lengths = stroke.widths.iter_mut().chain(&mut stroke.dashes);
            lengths.for_each(|length| *length *= factor);
        }
        Element::Text(text) => {
            [text.x, text.y] = transform.apply([text.x, text.y]);
            text.size *= factor;
        }
        Element::Image(image) => image.rect = transform.rect(&image.rect),
        Element::Tex(tex) => tex.rect = transform.rect(&tex.rect),
        Element::Geometry(geometry) => {
            geometry.width *= factor;
            geometry.object.transform(None, |p| transform.map(p));
        }
    }
    element
}

/// `None` if the element has no color, or has it already.
pub fn recolored(element: &Element, color: Color) -> Option<Element> {
    let mut element = element.clone();
    let current = match &mut element {
        Element::Stroke(stroke) => &mut stroke.color,
        Element::Text(text) => &mut text.color,
        Element::Geometry(geometry) => &mut geometry.color,
        Element::Image(_) | Element::Tex(_) => return None,
    };
    if *current == color {
        return None;
    }
    *current = color;
    Some(element)
}

/// `None` if the element has no lines, or they are as wide already. Differences due to the pressure are kept.
pub fn with_width(element: &Element, width: f64) -> Option<Element> {
    let mut element = element.clone();
    let current = match &mut element {
        Element::Stroke(stroke) => {
            let factor = width / stroke.width;
            if factor.is_finite() {
                stroke.widths.iter_mut().for_each(|width| *width *= factor);
            }
            &mut stroke.width
        }
        Element::Geometry(geometry) => &mut geometry.width,
        _ => return None,
    };
    if *current == width {
        return None;
    }
    *current = width;
    Some(element)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_PI_2;
    use vertex_xopp::{Stroke, Text};

    #[test]
    fn strokes_grow_with_their_lines() {
        let stroke = Element::Stroke(Stroke {
            width: 2.0,
            widths: vec![1.0],
            points: vec![[1.0, 1.0], [3.0, 1.0]],
            ..Stroke::default()
        });
        let turn = Transform::rotated([1.0, 1.0], FRAC_PI_2);
        let Element::Stroke(turned) =
            transformed(&stroke, turn.then(Transform::scaled([1.0, 1.0], 2.0, 2.0)))
        else {
            panic!()
        };
        assert!(
            (turned.points[1][0] - 1.0).abs() < 1e-9 && (turned.points[1][1] - 5.0).abs() < 1e-9
        );
        assert!((turned.width - 4.0).abs() < 1e-9 && (turned.widths[0] - 2.0).abs() < 1e-9);
        let Some(Element::Stroke(wide)) = with_width(&stroke, 6.0) else {
            panic!()
        };
        assert_eq!((wide.width, &wide.widths[..]), (6.0, &[3.0][..]));
    }

    #[test]
    fn text_limits_what_is_possible() {
        let text = Element::Text(Text {
            text: "a".into(),
            font: "Sans".into(),
            size: 12.0,
            x: 1.0,
            y: 2.0,
            color: Color::BLACK,
            audio: None,
        });
        let stroke = Element::Stroke(Stroke::default());
        let freedom = Freedom::of([&text, &stroke]);
        assert!(!freedom.rotate && !freedom.stretch);
        assert!(Freedom::of([&stroke]).rotate);
        assert!(recolored(&text, Color::BLACK).is_none());
        assert!(recolored(&text, Color::WHITE).is_some());
    }

    #[test]
    fn images_follow_what_they_show() {
        let rect = Rect {
            left: 10.0,
            top: 10.0,
            right: 30.0,
            bottom: 20.0,
        };
        let first = Transform::scaled([10.0, 10.0], 2.0, 1.0);
        let second = Transform::scaled([10.0, 10.0], 3.0, 2.0).then(Transform::moved([5.0, 0.0]));
        assert!(!first.has_shape_of(&second));
        assert!(first.has_shape_of(&first.then(Transform::moved([1.0, 2.0]))));
        let carried = first.carry(&second, &first.rect(&rect));
        assert_eq!(carried, second.rect(&rect));
    }
}
