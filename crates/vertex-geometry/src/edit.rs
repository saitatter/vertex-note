// SPDX-License-Identifier: AGPL-3.0-or-later
//! Changes of the structure of an object.

use std::collections::{HashMap, HashSet};

use crate::object::{boundary_index, clean_boundary};
use crate::{
    Camera, Constraint, ConstraintKind, EPSILON, EdgeId, EdgeKind, Face, FaceId, GeometryObject,
    GraphError, Vec2, Vec3, Vertex, VertexId, satisfied,
};

/// Vertices closer than this (in page units) are the same point.
pub const COINCIDENT: f64 = 1e-3;

impl GeometryObject {
    fn vertex_at(&self, position: Vec2) -> Option<VertexId> {
        let near = |v: &&Vertex| v.position.distance(position) <= COINCIDENT;
        self.vertices.iter().find(near).map(|v| v.id)
    }

    /// Whether the objects share a point.
    pub fn meets(&self, other: &Self) -> bool {
        let mut positions = other.vertices.iter().map(|v| v.position);
        positions.any(|position| self.vertex_at(position).is_some())
    }

    /// Adds everything from another object. Vertices at the same position become one.
    pub fn absorb(&mut self, other: &Self) {
        let mut vertices = HashMap::new();
        for vertex in &other.vertices {
            let id = self.vertex_at(vertex.position).unwrap_or_else(|| {
                let id = self.add_vertex(vertex.position);
                if let Some(added) = self.vertices.last_mut() {
                    (added.model, added.flags) = (vertex.model, vertex.flags);
                }
                id
            });
            vertices.insert(vertex.id, id);
        }
        let map = |ids: &[VertexId]| -> Vec<_> { ids.iter().map(|id| vertices[id]).collect() };

        let mut edges = HashMap::new();
        for edge in &other.edges {
            let (start, end) = (vertices[&edge.start], vertices[&edge.end]);
            if start == end && !edge.kind.is_circular() {
                continue;
            }
            // Drawing along an existing line does not double it.
            let twin = self.edges.iter().find(|e| {
                e.kind == edge.kind
                    && e.kind.is_straight()
                    && [(start, end), (end, start)].contains(&(e.start, e.end))
            });
            let id = match twin {
                Some(twin) => Ok(twin.id),
                None => self.add_edge(edge.kind, start, end, map(&edge.controls)),
            };
            if let Ok(id) = id {
                edges.insert(edge.id, id);
            }
        }
        for face in &other.faces {
            // Fails if merging left nothing of it.
            let _ = self.add_face(map(&face.vertices), face.fill);
        }
        for constraint in &other.constraints {
            let ids: Option<Vec<_>> = constraint
                .edges
                .iter()
                .map(|id| edges.get(id).copied())
                .collect();
            if let Some(ids) = ids {
                let _ = self.add_constraint(
                    constraint.kind,
                    map(&constraint.vertices),
                    ids,
                    constraint.value,
                );
            }
        }
    }

    /// Replaces a vertex by another one.
    pub fn merge_vertex(&mut self, source: VertexId, target: VertexId) -> bool {
        if source == target || self.vertex(source).is_none() || self.vertex(target).is_none() {
            return false;
        }
        let rename = |id: &mut VertexId| {
            if *id == source {
                *id = target;
            }
        };
        self.edges.retain_mut(|edge| {
            let was_circle = edge.start == edge.end;
            rename(&mut edge.start);
            rename(&mut edge.end);
            edge.controls.iter_mut().for_each(rename);
            let collapsed = edge.start == edge.end && !was_circle;
            let flat = edge.kind.is_circular() && edge.controls.first() == Some(&edge.start);
            !collapsed && !flat
        });
        self.faces.retain_mut(|face| {
            face.vertices.iter_mut().for_each(rename);
            clean_boundary(&mut face.vertices)
        });
        self.constraints.retain_mut(|constraint| {
            let count = constraint.vertices.len();
            constraint.vertices.iter_mut().for_each(rename);
            let mut seen = HashSet::new();
            constraint.vertices.retain(|id| seen.insert(*id));
            // Those between the two vertices lost their meaning.
            constraint.vertices.len() == count
        });
        self.vertices.retain(|v| v.id != source);
        self.drop_dangling();
        true
    }

    /// Gives everything but one edge its own copy of a vertex, and returns the copies.
    pub fn detach(&mut self, id: VertexId) -> Vec<VertexId> {
        let Some(vertex) = self.vertex(id).cloned() else {
            return vec![];
        };
        let users: Vec<_> = self
            .edges
            .iter()
            .filter(|e| e.start == id || e.end == id)
            .map(|e| e.id)
            .skip(1)
            .collect();
        if users.is_empty() {
            return vec![];
        }
        self.faces.retain(|f| !f.vertices.contains(&id));
        let copies = users.into_iter().map(|user| {
            let copy = self.add_vertex(vertex.position);
            if let Some(added) = self.vertices.last_mut() {
                added.model = vertex.model;
            }
            for edge in self.edges.iter_mut().filter(|e| e.id == user) {
                for end in [&mut edge.start, &mut edge.end] {
                    if *end == id {
                        *end = copy;
                    }
                }
            }
            copy
        });
        copies.collect()
    }

    /// Splits a straight edge at a vertex that exists already.
    pub fn split_edge_at(&mut self, id: EdgeId, vertex: VertexId) -> bool {
        let Some(edge) = self.edge(id).filter(|e| e.kind.is_straight()).cloned() else {
            return false;
        };
        if self.vertex(vertex).is_none() || [edge.start, edge.end].contains(&vertex) {
            return false;
        }
        if let Some(edge) = self.edges.iter_mut().find(|e| e.id == id) {
            edge.end = vertex;
        }
        for face in &mut self.faces {
            if let Some(index) = boundary_index(&face.vertices, edge.start, edge.end)
                && !face.vertices.contains(&vertex)
            {
                face.vertices.insert(index + 1, vertex);
            }
        }
        self.add_edge(edge.kind, vertex, edge.end, vec![]).is_ok()
    }

    pub fn remove_face(&mut self, id: FaceId) -> bool {
        let before = self.faces.len();
        self.faces.retain(|f| f.id != id);
        self.faces.len() != before
    }

    pub fn face(&self, id: FaceId) -> Option<&Face> {
        self.faces.iter().find(|f| f.id == id)
    }

    pub fn set_fill(&mut self, id: FaceId, fill: i32) {
        if let Some(face) = self.faces.iter_mut().find(|f| f.id == id) {
            face.fill = fill;
        }
    }

    /// The outline of a face that some selected straight edges enclose, in order.
    pub fn outline(&self, edges: &[EdgeId]) -> Option<Vec<VertexId>> {
        let mut rest: Vec<_> = edges
            .iter()
            .filter_map(|id| self.edge(*id))
            .filter(|e| e.kind == EdgeKind::Line)
            .map(|e| (e.start, e.end))
            .collect();
        let (first, mut last) = rest.pop()?;
        let mut outline = vec![first];
        while last != first {
            outline.push(last);
            let next = rest.iter().position(|(a, b)| *a == last || *b == last)?;
            let (a, b) = rest.swap_remove(next);
            last = if a == last { b } else { a };
        }
        (rest.is_empty() && outline.len() >= 3).then_some(outline)
    }

    /// Divides a face by a line between two of its vertices.
    pub fn split_face(&mut self, id: FaceId, a: VertexId, b: VertexId) -> Option<EdgeId> {
        let face = self.face(id)?.clone();
        let index = |vertex| face.vertices.iter().position(|v| *v == vertex);
        let (a, b) = (index(a)?, index(b)?);
        let (a, b) = (a.min(b), a.max(b));
        let count = face.vertices.len();
        if b - a < 2 || a + count - b < 2 {
            return None;
        }
        let first = face.vertices[a..=b].to_vec();
        let rest = face.vertices[b..].iter().chain(&face.vertices[..=a]);
        let second: Vec<_> = rest.copied().collect();
        let edge = self
            .add_line(face.vertices[a], face.vertices[b])
            .expect("the vertices belong to a face");
        self.remove_face(id);
        self.add_face(first, face.fill).ok()?;
        self.add_face(second, face.fill).ok()?;
        Some(edge)
    }

    /// Divides a face into triangles.
    pub fn triangulate(&mut self, id: FaceId) -> bool {
        let Some(face) = self.face(id).cloned() else {
            return false;
        };
        let mut rest: Vec<_> = face
            .vertices
            .iter()
            .filter_map(|id| Some((*id, self.position(*id)?)))
            .collect();
        let area: f64 = (0..rest.len())
            .map(|i| rest[i].1.cross(rest[(i + 1) % rest.len()].1))
            .sum();
        if rest.len() < 4 || area.abs() < EPSILON {
            return false;
        }
        let turn = |a: Vec2, b: Vec2, c: Vec2| (b - a).cross(c - b) * area.signum();
        let mut triangles = vec![];
        while rest.len() > 3 {
            let count = rest.len();
            let ear = (0..count).find(|&i| {
                let corner = [(i + count - 1) % count, i, (i + 1) % count];
                let [a, b, c] = corner.map(|i| rest[i].1);
                let inside =
                    |p: Vec2| turn(a, b, p) > 0.0 && turn(b, c, p) > 0.0 && turn(c, a, p) > 0.0;
                turn(a, b, c) > EPSILON
                    && !(0..count).any(|i| !corner.contains(&i) && inside(rest[i].1))
            });
            // Outlines that cross themselves have no ears.
            let Some(ear) = ear else {
                return false;
            };
            let (before, after) = (rest[(ear + count - 1) % count].0, rest[(ear + 1) % count].0);
            triangles.push((vec![before, rest[ear].0, after], Some((before, after))));
            rest.remove(ear);
        }
        triangles.push((rest.iter().map(|(id, _)| *id).collect(), None));
        self.remove_face(id);
        for (triangle, side) in triangles {
            let _ = self.add_face(triangle, face.fill);
            if let Some((a, b)) = side {
                let _ = self.add_line(a, b);
            }
        }
        true
    }

    /// Moves vertices. Constraints that hold a value adopt the new one, others that are violated are dropped,
    /// as the change was made on purpose.
    pub fn transform(&mut self, ids: Option<&[VertexId]>, map: impl Fn(Vec2) -> Vec2) {
        let moved: Vec<_> = self
            .vertices
            .iter()
            .filter(|v| ids.is_none_or(|ids| ids.contains(&v.id)))
            .map(|v| (v.id, map(v.position)))
            .collect();
        for (id, position) in moved {
            self.set_position(id, position);
        }
        self.accept_changes();
    }

    fn accept_changes(&mut self) {
        let measured: Vec<_> = self.constraints.iter().map(|c| self.measure(c)).collect();
        for (constraint, value) in self.constraints.iter_mut().zip(measured) {
            constraint.value = value.unwrap_or(constraint.value);
        }
        let object = self.clone();
        self.constraints.retain(|c| satisfied(&object, c));
    }

    /// The current value of what a constraint can hold.
    pub fn measure(&self, constraint: &Constraint) -> Option<f64> {
        let edge = || self.edge(*constraint.edges.first()?);
        match constraint.kind {
            ConstraintKind::FixedLength => {
                let id = |index: usize| constraint.vertices.get(index).copied();
                Some(self.position(id(0)?)?.distance(self.position(id(1)?)?))
            }
            ConstraintKind::Radius => {
                let edge = edge()?;
                let center = self.position(*edge.controls.first()?)?;
                Some(center.distance(self.position(edge.start)?))
            }
            ConstraintKind::FixedAngle => {
                let edge = edge()?;
                let along = self.position(edge.end)? - self.position(edge.start)?;
                Some(along.y.atan2(along.x))
            }
            _ => None,
        }
    }

    pub fn set_value(&mut self, id: crate::ConstraintId, value: f64) -> Result<(), GraphError> {
        let constraint = self.constraints.iter_mut().find(|c| c.id == id);
        constraint.ok_or(GraphError::InvalidId)?.value = value;
        Ok(())
    }

    // Space

    pub fn add_vertex_3d(&mut self, model: Vec3, camera: &Camera) -> VertexId {
        let id = self.add_vertex(camera.project(model));
        if let Some(added) = self.vertices.last_mut() {
            added.model = model;
        }
        id
    }

    /// Moves a vertex in space.
    pub fn set_model(&mut self, id: VertexId, model: Vec3, camera: &Camera) {
        if let Some(vertex) = self.vertices.iter_mut().find(|v| v.id == id) {
            (vertex.model, vertex.position) = (model, camera.project(model));
        }
    }

    /// Shows the object from another side.
    pub fn project(&mut self, camera: &Camera) {
        for vertex in &mut self.vertices {
            vertex.position = camera.project(vertex.model);
        }
        self.accept_changes();
    }

    /// Whether the object has any depth.
    pub fn is_spatial(&self) -> bool {
        self.vertices.iter().any(|v| v.model.z.abs() > EPSILON)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectId, rectangle, solve};

    fn square(x: f64) -> GeometryObject {
        rectangle(
            ObjectId(1),
            Vec2::new(x, 0.0),
            Vec2::new(x + 10.0, 10.0),
            99,
        )
    }

    #[test]
    fn squares_share_a_side_when_merged() {
        let mut object = square(0.0);
        assert!(object.meets(&square(10.0)) && !object.meets(&square(11.0)));
        object.absorb(&square(10.0));
        let counts = |o: &GeometryObject| (o.vertices().len(), o.edges().len(), o.faces().len());
        assert_eq!(counts(&object), (6, 7, 2));
        let before = object.clone();
        object.absorb(&square(20.5));
        assert_eq!(counts(&object), (10, 11, 3));
        assert_eq!(before.vertices(), &object.vertices()[..6]);
    }

    #[test]
    fn merging_vertices_removes_what_collapses() {
        let mut object = square(0.0);
        let [a, b, c, _] = [0, 1, 2, 3].map(|i| object.vertices()[i].id);
        object
            .add_constraint(ConstraintKind::Horizontal, vec![a, b], vec![], 0.0)
            .unwrap();
        assert!(object.merge_vertex(a, b) && !object.merge_vertex(a, c));
        assert_eq!((object.edges().len(), object.vertices().len()), (3, 3));
        assert_eq!(object.faces()[0].vertices.len(), 3);
        assert!(object.constraints().is_empty());
        assert!(object.merge_vertex(b, c));
        assert!(object.faces().is_empty());
    }

    #[test]
    fn detached_edges_do_not_share_vertices() {
        let mut object = square(0.0);
        let corner = object.vertices()[0].id;
        assert_eq!(object.detach(corner).len(), 1);
        assert_eq!((object.vertices().len(), object.edges().len()), (5, 4));
        assert!(object.faces().is_empty() && object.detach(corner).is_empty());
    }

    #[test]
    fn faces_are_divided() {
        let mut object = square(0.0);
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| object.vertices()[i].id);
        let face = object.faces()[0].id;
        assert!(object.split_face(face, a, b).is_none());
        assert!(object.split_face(face, d, b).is_some());
        assert_eq!((object.faces().len(), object.edges().len()), (2, 5));
        assert!(object.faces().iter().all(|f| f.vertices.len() == 3));
        assert!(object.faces().iter().any(|f| f.vertices.contains(&c)));

        // Concave, so that cutting from the first vertex would leave the outline.
        let points = [(0.0, 0.0), (4.0, 4.0), (0.0, 8.0), (10.0, 4.0)];
        let mut arrow = GeometryObject::new(ObjectId(1));
        let ids = points.map(|(x, y)| arrow.add_vertex(Vec2::new(x, y)));
        let face = arrow.add_face(ids.to_vec(), 5).unwrap();
        assert!(arrow.triangulate(face) && arrow.faces().len() == 2);
        assert!(
            arrow
                .faces()
                .iter()
                .all(|f| f.vertices.contains(&ids[1]) && f.vertices.contains(&ids[3]))
        );
    }

    #[test]
    fn selected_edges_enclose_an_area() {
        let object = square(0.0);
        let mut edges: Vec<_> = object.edges().iter().map(|e| e.id).collect();
        edges.swap(1, 2);
        assert_eq!(object.outline(&edges).unwrap().len(), 4);
        assert!(object.outline(&edges[..3]).is_none());
    }

    #[test]
    fn constraints_follow_transformations() {
        let mut object = square(0.0);
        let [a, b] = [0, 1].map(|i| object.vertices()[i].id);
        let side = object.edges()[0].id;
        let mut constrain = |kind, vertices, edges, value| {
            object.add_constraint(kind, vertices, edges, value).unwrap();
        };
        constrain(ConstraintKind::FixedLength, vec![a, b], vec![], 10.0);
        constrain(ConstraintKind::Horizontal, vec![a, b], vec![], 0.0);
        constrain(ConstraintKind::FixedAngle, vec![], vec![side], 0.0);
        object.transform(None, |p| Vec2::new(-p.y, p.x) * 2.0);
        let left: Vec<_> = object.constraints().iter().map(|c| c.kind).collect();
        assert_eq!(
            left,
            [ConstraintKind::FixedLength, ConstraintKind::FixedAngle]
        );
        let before = object.clone();
        solve(&mut object, 32);
        for (a, b) in object.vertices().iter().zip(before.vertices()) {
            assert!(a.position.distance(b.position) < 1e-6);
        }
        assert!((object.measure(&object.constraints()[0]).unwrap() - 20.0).abs() < 1e-9);
    }
}
