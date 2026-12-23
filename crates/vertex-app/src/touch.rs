// SPDX-License-Identifier: AGPL-3.0-or-later
//! Moving and zooming with fingers.

use gpui::{Pixels, Point, point, px};

/// What fingers want the window to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub offset: Point<Pixels>,
    pub zoom: f32,
    /// What stays below the fingers while zooming.
    pub anchor: Point<Pixels>,
}

/// The fingers on the screen, in the order they arrived.
#[derive(Default)]
pub struct Touches(Vec<(u32, Point<Pixels>)>);

impl Touches {
    pub fn count(&self) -> usize {
        self.0.len()
    }

    pub fn down(&mut self, id: u32, position: Point<Pixels>) {
        self.up(id);
        self.0.push((id, position));
    }

    pub fn up(&mut self, id: u32) {
        self.0.retain(|(other, _)| *other != id);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Center and spread of the first two fingers.
    fn shape(&self) -> Option<(Point<Pixels>, f32)> {
        match &self.0[..] {
            [] => None,
            [(_, only)] => Some((*only, 0.0)),
            [(_, a), (_, b), ..] => {
                let center = point((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                let spread = (a.x - b.x).as_f32().hypot((a.y - b.y).as_f32());
                Some((center, spread))
            }
        }
    }

    pub fn moved(&mut self, id: u32, position: Point<Pixels>) -> Option<Motion> {
        let (before, spread) = self.shape()?;
        self.0.iter_mut().find(|(other, _)| *other == id)?.1 = position;
        let (after, new_spread) = self.shape()?;
        // Fingers that are close to each other would make the zoom jump.
        let zoom = if spread > 20.0 && new_spread > 20.0 {
            new_spread / spread
        } else {
            1.0
        };
        Some(Motion {
            offset: after - before,
            zoom,
            anchor: after,
        })
    }
}

pub fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingers_move_and_zoom() {
        let mut touches = Touches::default();
        touches.down(7, at(100.0, 100.0));
        let motion = touches.moved(7, at(110.0, 95.0)).unwrap();
        assert_eq!((motion.offset, motion.zoom), (at(10.0, -5.0), 1.0));
        touches.down(8, at(210.0, 95.0));
        let motion = touches.moved(8, at(310.0, 95.0)).unwrap();
        assert_eq!((motion.offset, motion.zoom), (at(50.0, 0.0), 2.0));
        assert_eq!(motion.anchor, at(210.0, 95.0));
        assert!(touches.moved(9, at(0.0, 0.0)).is_none());
        // Lifting one finger does not make the page jump.
        touches.up(7);
        assert_eq!(touches.count(), 1);
        let motion = touches.moved(8, at(311.0, 95.0)).unwrap();
        assert_eq!(motion.offset, at(1.0, 0.0));
    }
}
