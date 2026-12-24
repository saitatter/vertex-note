// SPDX-License-Identifier: AGPL-3.0-or-later
//! Common shapes, and the projection of those in space.

use std::f64::consts::FRAC_PI_4;

use crate::edit::COINCIDENT;
use crate::{EdgeKind, GeometryObject, ObjectId, Vec2, Vec3};

const VALID: &str = "the references of new objects are valid";

pub fn segment(id: ObjectId, start: Vec2, end: Vec2, kind: EdgeKind) -> GeometryObject {
    let mut object = GeometryObject::new(id);
    let (start, end) = (object.add_vertex(start), object.add_vertex(end));
    object.add_edge(kind, start, end, vec![]).expect(VALID);
    object
}

/// Negative values of `fill` leave the shape empty, like in [`crate::Face`].
pub fn rectangle(id: ObjectId, a: Vec2, b: Vec2, fill: i32) -> GeometryObject {
    let corners = [a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y), a];
    polyline(id, &corners, fill).unwrap_or_else(|| GeometryObject::new(id))
}

/// Closed if it ends where it starts. `None` if there are not enough points.
pub fn polyline(id: ObjectId, points: &[Vec2], fill: i32) -> Option<GeometryObject> {
    let mut points = points.to_vec();
    points.dedup_by(|a, b| a.distance(*b) <= COINCIDENT);
    let closed = points.len() > 3 && points[0].distance(points[points.len() - 1]) <= COINCIDENT;
    if closed {
        points.pop();
    }
    if points.len() < 2 {
        return None;
    }
    let mut object = GeometryObject::new(id);
    let vertices: Vec<_> = points.iter().map(|p| object.add_vertex(*p)).collect();
    for pair in vertices.windows(2) {
        object.add_line(pair[0], pair[1]).expect(VALID);
    }
    if closed {
        object
            .add_line(vertices[vertices.len() - 1], vertices[0])
            .expect(VALID);
        if fill >= 0 {
            object.add_face(vertices, fill).expect(VALID);
        }
    }
    Some(object)
}

/// `rim` is any point on the circle.
pub fn circle(id: ObjectId, center: Vec2, rim: Vec2, kind: EdgeKind) -> GeometryObject {
    arc_between(id, center, rim, None, kind)
}

/// From `start` in the direction of the y axis, which points down, until the direction of `end` is reached.
pub fn arc(id: ObjectId, center: Vec2, start: Vec2, end: Vec2) -> GeometryObject {
    let radius = center.distance(start);
    let end = (end - center).normalized().map(|d| center + d * radius);
    arc_between(id, center, start, end, EdgeKind::Arc)
}

fn arc_between(
    id: ObjectId,
    center: Vec2,
    start: Vec2,
    end: Option<Vec2>,
    kind: EdgeKind,
) -> GeometryObject {
    let mut object = GeometryObject::new(id);
    let (center, start) = (object.add_vertex(center), object.add_vertex(start));
    let end = end.map_or(start, |end| object.add_vertex(end));
    object
        .add_edge(kind, start, end, vec![center])
        .expect(VALID);
    object
}

/// Wireframe of a box around the origin of the model space.
pub fn cuboid(id: ObjectId, size: Vec3, fill: i32, camera: &Camera) -> GeometryObject {
    let mut object = GeometryObject::new(id);
    let mut vertices = vec![];
    for z in [-0.5, 0.5] {
        for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            let model = Vec3 {
                x: x * size.x,
                y: y * size.y,
                z: z * size.z,
            };
            vertices.push(object.add_vertex_3d(model, camera));
        }
    }
    let ring = [0, 1, 2, 3].map(|i| (i, (i + 1) % 4));
    let edges = ring
        .into_iter()
        .chain(ring.map(|(a, b)| (a + 4, b + 4)))
        .chain([0, 1, 2, 3].map(|i| (i, i + 4)));
    for (a, b) in edges {
        object.add_line(vertices[a], vertices[b]).expect(VALID);
    }
    if fill >= 0 {
        let sides = ring.map(|(a, b)| [a, b, b + 4, a + 4]);
        for face in [[0, 1, 2, 3], [4, 5, 6, 7]].into_iter().chain(sides) {
            let face = face.map(|i| vertices[i]).to_vec();
            object.add_face(face, fill).expect(VALID);
        }
    }
    object
}

/// Parallel projection of model space onto the page. Angles are in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f64,
    pub pitch: f64,
    pub zoom: f64,
    /// Where the origin of the model space is on the page.
    pub origin: Vec2,
}

impl Camera {
    pub fn front(origin: Vec2) -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            origin,
        }
    }

    pub fn top(origin: Vec2) -> Self {
        Self {
            pitch: -std::f64::consts::FRAC_PI_2,
            ..Self::front(origin)
        }
    }

    /// Lengths along all three axes appear equally shortened.
    pub fn isometric(origin: Vec2) -> Self {
        Self {
            yaw: FRAC_PI_4,
            pitch: -(1.0 / 3f64.sqrt()).asin(),
            ..Self::front(origin)
        }
    }

    /// The directions of the three axes on the page.
    fn axes(&self) -> [Vec2; 3] {
        let ((sin_yaw, cos_yaw), (sin_pitch, cos_pitch)) =
            (self.yaw.sin_cos(), self.pitch.sin_cos());
        [
            Vec2::new(cos_yaw, sin_pitch * sin_yaw),
            Vec2::new(0.0, cos_pitch),
            Vec2::new(sin_yaw, -sin_pitch * cos_yaw),
        ]
        .map(|axis| axis * self.zoom)
    }

    pub fn project(&self, p: Vec3) -> Vec2 {
        let [x, y, z] = self.axes();
        self.origin + x * p.x + y * p.y + z * p.z
    }

    /// The point in space that is shown at a position on the page, on the plane that goes through `anchor` and
    /// spans the two axes that are visible best.
    pub fn unproject(&self, position: Vec2, anchor: Vec3) -> Vec3 {
        let [x, y, z] = self.axes();
        let offset = position - self.project(anchor);
        let solve = |a: Vec2, b: Vec2| {
            let area = a.cross(b);
            (offset.cross(b) / area, a.cross(offset) / area)
        };
        let areas = [x.cross(y), x.cross(z), y.cross(z)].map(f64::abs);
        let mut p = anchor;
        if areas[0] >= areas[1] && areas[0] >= areas[2] {
            let (dx, dy) = solve(x, y);
            (p.x, p.y) = (p.x + dx, p.y + dy);
        } else if areas[1] >= areas[2] {
            let (dx, dz) = solve(x, z);
            (p.x, p.z) = (p.x + dx, p.z + dz);
        } else {
            let (dy, dz) = solve(y, z);
            (p.y, p.z) = (p.y + dy, p.z + dz);
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polylines_close_at_their_start() {
        let points = [(0.0, 0.0), (0.0, 0.0), (9.0, 0.0), (9.0, 9.0), (0.0, 0.0)];
        let points = points.map(|(x, y)| Vec2::new(x, y));
        let closed = polyline(ObjectId(1), &points, 7).unwrap();
        assert_eq!((closed.vertices().len(), closed.edges().len()), (3, 3));
        assert_eq!(closed.faces().len(), 1);
        let open = polyline(ObjectId(1), &points[..4], 7).unwrap();
        assert_eq!((open.edges().len(), open.faces().len()), (2, 0));
        assert!(polyline(ObjectId(1), &points[..2], 7).is_none());
    }

    #[test]
    fn arcs_end_on_the_circle() {
        let object = arc(
            ObjectId(1),
            Vec2::new(0.0, 0.0),
            Vec2::new(2.0, 0.0),
            Vec2::new(0.0, 50.0),
        );
        let end = object.position(object.edges()[0].end).unwrap();
        assert!(end.distance(Vec2::new(0.0, 2.0)) < 1e-9);
    }

    #[test]
    fn boxes_are_seen_from_all_sides() {
        let size = Vec3 {
            x: 2.0,
            y: 2.0,
            z: 2.0,
        };
        let mut object = cuboid(
            ObjectId(1),
            size,
            50,
            &Camera::isometric(Vec2::new(10.0, 10.0)),
        );
        assert_eq!((object.edges().len(), object.faces().len()), (12, 6));
        assert!(object.is_spatial());
        let lengths = object.edges().iter().map(|e| {
            let position = |id| object.position(id).unwrap();
            position(e.start).distance(position(e.end))
        });
        let expected = 2.0 * (2.0f64 / 3.0).sqrt();
        assert!(lengths.into_iter().all(|l| (l - expected).abs() < 1e-9));
        for camera in [Camera::front(Vec2::default()), Camera::top(Vec2::default())] {
            object.project(&camera);
            let bounds = object.bounds().unwrap();
            assert!(bounds.min.distance(Vec2::new(-1.0, -1.0)) < 1e-9);
            assert!(bounds.max.distance(Vec2::new(1.0, 1.0)) < 1e-9);
        }
    }

    #[test]
    fn points_on_the_page_have_a_place_in_space() {
        let anchor = Vec3 {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        };
        let target = Vec2::new(40.0, 7.0);
        let origin = Vec2::new(5.0, 5.0);
        for camera in [
            Camera::front(origin),
            Camera::top(origin),
            Camera::isometric(origin),
        ] {
            let p = camera.unproject(target, anchor);
            assert!(camera.project(p).distance(target) < 1e-9);
        }
    }
}
