// SPDX-License-Identifier: AGPL-3.0-or-later
use std::collections::HashMap;

use crate::{Bounds, EPSILON, EdgeId, GeometryObject, ObjectId, Vec2, VertexId};

/// Ordered from weakest to strongest: a stronger kind wins over a closer candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SnapKind {
    Grid,
    OnEdge,
    Midpoint,
    Intersection,
    Vertex,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapTarget {
    pub kind: SnapKind,
    pub point: Vec2,
    pub object: Option<ObjectId>,
    pub vertex: Option<VertexId>,
    pub edge: Option<EdgeId>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub spacing: Vec2,
    pub offset: Vec2,
}

impl Grid {
    /// The spacing must not be zero.
    pub fn nearest(&self, point: Vec2) -> SnapTarget {
        let round = |v: f64, step: f64, offset: f64| ((v - offset) / step).round() * step + offset;
        SnapTarget {
            kind: SnapKind::Grid,
            point: Vec2::new(
                round(point.x, self.spacing.x, self.offset.x),
                round(point.y, self.spacing.y, self.offset.y),
            ),
            object: None,
            vertex: None,
            edge: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Segment {
    object: ObjectId,
    edge: EdgeId,
    a: Vec2,
    b: Vec2,
}

#[derive(Clone, Copy)]
enum Item {
    Vertex(ObjectId, VertexId, Vec2),
    Segment(Segment),
}

/// Spatial hash over the vertices and straight edges of a page.
pub struct SnapIndex {
    items: Vec<Item>,
    cells: HashMap<(i32, i32), Vec<usize>>,
    /// Items too large to be worth hashing.
    large: Vec<usize>,
}

const CELL: f64 = 64.0;
const MAX_CELLS_PER_ITEM: i64 = 256;

fn cells(bounds: &Bounds) -> (std::ops::RangeInclusive<i32>, std::ops::RangeInclusive<i32>) {
    let cell = |v: f64| (v / CELL).floor() as i32;
    (
        cell(bounds.min.x)..=cell(bounds.max.x),
        cell(bounds.min.y)..=cell(bounds.max.y),
    )
}

fn item_bounds(item: &Item) -> Bounds {
    match item {
        Item::Vertex(_, _, p) => Bounds { min: *p, max: *p },
        Item::Segment(s) => Bounds {
            min: Vec2::new(s.a.x.min(s.b.x), s.a.y.min(s.b.y)),
            max: Vec2::new(s.a.x.max(s.b.x), s.a.y.max(s.b.y)),
        },
    }
}

impl SnapIndex {
    pub fn new<'a>(objects: impl IntoIterator<Item = &'a GeometryObject>) -> Self {
        let mut index = Self {
            items: vec![],
            cells: HashMap::new(),
            large: vec![],
        };
        for object in objects {
            for v in object.vertices() {
                index.insert(Item::Vertex(object.id, v.id, v.position));
            }
            for e in object.edges().iter().filter(|e| e.kind.is_straight()) {
                if let (Some(a), Some(b)) = (object.position(e.start), object.position(e.end)) {
                    index.insert(Item::Segment(Segment {
                        object: object.id,
                        edge: e.id,
                        a,
                        b,
                    }));
                }
            }
        }
        index
    }

    fn insert(&mut self, item: Item) {
        let id = self.items.len();
        let (xs, ys) = cells(&item_bounds(&item));
        let span =
            |r: &std::ops::RangeInclusive<i32>| i64::from(*r.end()) - i64::from(*r.start()) + 1;
        if span(&xs).saturating_mul(span(&ys)) > MAX_CELLS_PER_ITEM {
            self.large.push(id);
        } else {
            for x in xs {
                for y in ys.clone() {
                    self.cells.entry((x, y)).or_default().push(id);
                }
            }
        }
        self.items.push(item);
    }

    fn nearby(&self, area: &Bounds) -> Vec<Item> {
        let (xs, ys) = cells(area);
        let mut ids = self.large.clone();
        for x in xs {
            for y in ys.clone() {
                ids.extend(self.cells.get(&(x, y)).into_iter().flatten());
            }
        }
        ids.sort_unstable();
        ids.dedup();
        let items = ids.into_iter().map(|id| self.items[id]);
        items
            .filter(|item| item_bounds(item).overlaps(area))
            .collect()
    }

    /// Best target within `radius` page units of `point`, falling back to the grid.
    pub fn snap(&self, point: Vec2, radius: f64, grid: Option<Grid>) -> Option<SnapTarget> {
        self.snap_except(point, radius, grid, |_| false)
    }

    /// Like [`Self::snap`], but ignores some targets.
    pub fn snap_except(
        &self,
        point: Vec2,
        radius: f64,
        grid: Option<Grid>,
        ignored: impl Fn(&SnapTarget) -> bool,
    ) -> Option<SnapTarget> {
        let mut found: Vec<SnapTarget> = vec![];
        let mut segments: Vec<Segment> = vec![];
        for item in self.nearby(&Bounds::around(point, radius)) {
            match item {
                Item::Vertex(object, vertex, point) => found.push(SnapTarget {
                    kind: SnapKind::Vertex,
                    point,
                    object: Some(object),
                    vertex: Some(vertex),
                    edge: None,
                }),
                Item::Segment(s) => {
                    let target = |kind, point| SnapTarget {
                        kind,
                        point,
                        object: Some(s.object),
                        vertex: None,
                        edge: Some(s.edge),
                    };
                    found.push(target(SnapKind::Midpoint, s.a.lerp(s.b, 0.5)));
                    found.extend(project(point, s.a, s.b).map(|p| target(SnapKind::OnEdge, p)));
                    let crossings = segments.iter().filter_map(|other| intersect(&s, other));
                    found.extend(crossings.map(|p| target(SnapKind::Intersection, p)));
                    segments.push(s);
                }
            }
        }
        found.retain(|target| !ignored(target));
        let grid = grid.filter(|g| g.spacing.x > 0.0 && g.spacing.y > 0.0);
        found.extend(grid.map(|grid| grid.nearest(point)));

        let distance = |t: &SnapTarget| t.point.distance(point);
        found
            .into_iter()
            .filter(|t| distance(t) <= radius)
            .max_by(|a, b| {
                a.kind
                    .cmp(&b.kind)
                    .then_with(|| distance(b).total_cmp(&distance(a)))
            })
    }
}

fn project(p: Vec2, a: Vec2, b: Vec2) -> Option<Vec2> {
    let along = b - a;
    let length_squared = along.dot(along);
    let t = (p - a).dot(along) / length_squared;
    (length_squared > EPSILON && (0.0..=1.0).contains(&t)).then(|| a + along * t)
}

fn intersect(lhs: &Segment, rhs: &Segment) -> Option<Vec2> {
    let (r, s) = (lhs.b - lhs.a, rhs.b - rhs.a);
    let denominator = r.cross(s);
    if denominator.abs() < EPSILON {
        return None;
    }
    let delta = rhs.a - lhs.a;
    let (t, u) = (delta.cross(s) / denominator, delta.cross(r) / denominator);
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| lhs.a + r * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cross() -> GeometryObject {
        let mut o = GeometryObject::new(ObjectId(7));
        for (a, b) in [((0.0, 50.0), (200.0, 50.0)), ((60.0, 0.0), (60.0, 5000.0))] {
            let (a, b) = (
                o.add_vertex(Vec2::new(a.0, a.1)),
                o.add_vertex(Vec2::new(b.0, b.1)),
            );
            o.add_line(a, b).unwrap();
        }
        o
    }

    #[test]
    fn prefers_strong_targets_over_close_ones() {
        let index = SnapIndex::new([&cross()]);
        let snap = |x, y| {
            index
                .snap(Vec2::new(x, y), 8.0, None)
                .map(|t| (t.kind, t.point))
        };
        assert_eq!(
            snap(3.0, 51.0),
            Some((SnapKind::Vertex, Vec2::new(0.0, 50.0)))
        );
        assert_eq!(
            snap(63.0, 51.0),
            Some((SnapKind::Intersection, Vec2::new(60.0, 50.0)))
        );
        assert_eq!(
            snap(104.0, 52.0),
            Some((SnapKind::Midpoint, Vec2::new(100.0, 50.0)))
        );
        assert_eq!(
            snap(150.0, 52.0),
            Some((SnapKind::OnEdge, Vec2::new(150.0, 50.0)))
        );
        assert_eq!(
            snap(64.0, 3000.0),
            Some((SnapKind::OnEdge, Vec2::new(60.0, 3000.0)))
        );
        assert_eq!(snap(150.0, 80.0), None);
    }

    #[test]
    fn grid_is_the_last_resort() {
        let index = SnapIndex::new([&cross()]);
        let grid = Some(Grid {
            spacing: Vec2::new(10.0, 10.0),
            offset: Vec2::new(2.0, 0.0),
        });
        let hit = index.snap(Vec2::new(151.0, 81.0), 8.0, grid).unwrap();
        assert_eq!(
            (hit.kind, hit.point),
            (SnapKind::Grid, Vec2::new(152.0, 80.0))
        );
        assert_eq!(
            index.snap(Vec2::new(2.0, 49.0), 8.0, grid).unwrap().kind,
            SnapKind::Vertex
        );
    }
}
