// SPDX-License-Identifier: AGPL-3.0-or-later
//! Strokes that are being written.

use vertex_xopp::{Color, Stroke, Tool};

/// Lightest possible touch, so that a stroke never disappears completely.
const MIN_PRESSURE: f64 = 0.05;
/// Points closer than this (in page units) add nothing but size.
const MIN_DISTANCE: f64 = 0.1;

/// Whether a stroke is within `radius` of a point.
pub fn touches(stroke: &Stroke, [x, y]: [f64; 2], radius: f64) -> bool {
    let reach = radius + stroke.width / 2.0;
    let near = |a: &[f64; 2], b: &[f64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx * dx + dy * dy;
        let t = if length > 0.0 {
            ((x - a[0]) * dx + (y - a[1]) * dy) / length
        } else {
            0.0
        };
        let t = t.clamp(0.0, 1.0);
        (a[0] + t * dx - x).hypot(a[1] + t * dy - y) <= reach
    };
    stroke
        .points
        .windows(2)
        .any(|pair| near(&pair[0], &pair[1]))
}

/// A stroke that is still being written.
pub struct Draft {
    pub page: usize,
    pub stroke: Stroke,
    /// The pressure of the last point belongs to the segment that follows it.
    pressure: Option<f64>,
}

impl Draft {
    /// `pressure` is `None` for devices that do not measure it.
    pub fn new(
        page: usize,
        tool: Tool,
        color: Color,
        width: f64,
        point: [f64; 2],
        pressure: Option<f64>,
    ) -> Self {
        let pressure = pressure.filter(|_| tool == Tool::Pen);
        let stroke = Stroke {
            tool,
            color,
            width,
            points: vec![point],
            ..Stroke::default()
        };
        Self {
            page,
            stroke,
            pressure,
        }
    }

    pub fn push(&mut self, point: [f64; 2], pressure: Option<f64>) {
        let last = self.stroke.points[self.stroke.points.len() - 1];
        if (point[0] - last[0]).hypot(point[1] - last[1]) < MIN_DISTANCE {
            return;
        }
        if let Some(current) = self.pressure {
            self.stroke
                .widths
                .push(self.stroke.width * current.max(MIN_PRESSURE));
            self.pressure = pressure.or(self.pressure);
        }
        self.stroke.points.push(point);
    }

    /// Turns a tap into a dot.
    pub fn finish(mut self) -> (usize, Stroke) {
        if self.stroke.points.len() == 1 {
            let [x, y] = self.stroke.points[0];
            self.push([x + MIN_DISTANCE, y], None);
        }
        (self.page, self.stroke)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_sets_the_width_of_each_segment() {
        let mut draft = Draft::new(0, Tool::Pen, Color::hex(0), 2.0, [0.0, 0.0], Some(0.5));
        draft.push([1.0, 0.0], Some(1.0));
        draft.push([1.01, 0.0], Some(0.2));
        draft.push([2.0, 0.0], Some(0.0));
        draft.push([3.0, 0.0], Some(0.0));
        let stroke = draft.finish().1;
        assert_eq!(stroke.points.len(), 4);
        assert_eq!(stroke.widths, [1.0, 2.0, 2.0 * MIN_PRESSURE]);

        let tap = Draft::new(0, Tool::Pen, Color::hex(0), 2.0, [0.0, 0.0], Some(0.5))
            .finish()
            .1;
        assert_eq!((tap.points.len(), tap.widths.len()), (2, 1));
    }
}
