// SPDX-License-Identifier: AGPL-3.0-or-later
use std::collections::HashSet;
use std::f64::consts::TAU;
use std::fmt;

use crate::{Bounds, EPSILON, Vec2, Vec3};

/// Number of segments a full circle is approximated with.
const CIRCLE_SEGMENTS: f64 = 32.0;

macro_rules! id_type {
    ($($name:ident),*) => {$(
        /// Object-local identifier. Zero is reserved as invalid in the file format.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u64);
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    )*};
}
id_type!(ObjectId, VertexId, EdgeId, FaceId, ConstraintId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexFlags(pub u32);

impl VertexFlags {
    pub const EXPLICIT: Self = Self(1);
    pub const DERIVED: Self = Self(1 << 1);
    pub const LOCKED: Self = Self(1 << 2);
    pub const HIDDEN: Self = Self(1 << 3);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Vertex {
    pub id: VertexId,
    /// Position on the page.
    pub position: Vec2,
    /// Position in model space; equals `position` with `z = 0` for flat drawings.
    pub model: Vec3,
    pub flags: VertexFlags,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    Line,
    /// Counter-clockwise (in page coordinates) around the first control vertex.
    Arc,
    CubicBezier,
    ConstructionLine,
    ConstructionCircle,
}

impl EdgeKind {
    pub fn is_circular(self) -> bool {
        matches!(self, Self::Arc | Self::ConstructionCircle)
    }

    pub fn is_straight(self) -> bool {
        matches!(self, Self::Line | Self::ConstructionLine)
    }

    pub fn is_construction(self) -> bool {
        matches!(self, Self::ConstructionLine | Self::ConstructionCircle)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub id: EdgeId,
    pub kind: EdgeKind,
    pub start: VertexId,
    pub end: VertexId,
    pub controls: Vec<VertexId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub id: FaceId,
    pub vertices: Vec<VertexId>,
    /// Fill opacity, 0..=255; negative means unfilled.
    pub fill: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstraintKind {
    Coincident,
    Horizontal,
    Vertical,
    Parallel,
    Perpendicular,
    EqualLength,
    FixedLength,
    /// `value` is the absolute direction of the edge in radians.
    FixedAngle,
    Radius,
    OnEdge,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Constraint {
    pub id: ConstraintId,
    pub kind: ConstraintKind,
    pub vertices: Vec<VertexId>,
    pub edges: Vec<EdgeId>,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphError {
    InvalidId,
    DuplicateId(u64),
    UnknownVertex(VertexId),
    UnknownEdge(EdgeId),
    DegenerateFace,
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidId => write!(f, "zero is not a valid id"),
            Self::DuplicateId(id) => write!(f, "id {id} is used more than once"),
            Self::UnknownVertex(id) => write!(f, "vertex {id} does not exist"),
            Self::UnknownEdge(id) => write!(f, "edge {id} does not exist"),
            Self::DegenerateFace => write!(f, "a face needs at least three distinct vertices"),
        }
    }
}

impl std::error::Error for GraphError {}

/// A vertex/edge/face graph whose references are always valid.
#[derive(Clone, Debug, PartialEq)]
pub struct GeometryObject {
    pub id: ObjectId,
    pub(crate) vertices: Vec<Vertex>,
    pub(crate) edges: Vec<Edge>,
    pub(crate) faces: Vec<Face>,
    pub(crate) constraints: Vec<Constraint>,
}

fn next_id(ids: impl Iterator<Item = u64>) -> u64 {
    ids.max().map_or(1, |id| id + 1)
}

fn check_new_id(id: u64, mut existing: impl Iterator<Item = u64>) -> Result<(), GraphError> {
    if id == 0 || id == u64::MAX {
        return Err(GraphError::InvalidId);
    }
    if existing.any(|other| other == id) {
        return Err(GraphError::DuplicateId(id));
    }
    Ok(())
}

impl GeometryObject {
    pub fn new(id: ObjectId) -> Self {
        Self {
            id,
            vertices: vec![],
            edges: vec![],
            faces: vec![],
            constraints: vec![],
        }
    }

    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }
    pub fn constraints(&self) -> &[Constraint] {
        &self.constraints
    }
    pub fn vertex(&self, id: VertexId) -> Option<&Vertex> {
        self.vertices.iter().find(|v| v.id == id)
    }
    pub fn edge(&self, id: EdgeId) -> Option<&Edge> {
        self.edges.iter().find(|e| e.id == id)
    }
    pub fn constraint(&self, id: ConstraintId) -> Option<&Constraint> {
        self.constraints.iter().find(|c| c.id == id)
    }
    pub fn position(&self, id: VertexId) -> Option<Vec2> {
        self.vertex(id).map(|v| v.position)
    }

    pub fn add_vertex(&mut self, position: Vec2) -> VertexId {
        let id = VertexId(next_id(self.vertices.iter().map(|v| v.id.0)));
        let model = Vec3 {
            x: position.x,
            y: position.y,
            z: 0.0,
        };
        self.vertices.push(Vertex {
            id,
            position,
            model,
            flags: VertexFlags::EXPLICIT,
        });
        id
    }

    pub fn add_edge(
        &mut self,
        kind: EdgeKind,
        start: VertexId,
        end: VertexId,
        controls: Vec<VertexId>,
    ) -> Result<EdgeId, GraphError> {
        let id = EdgeId(next_id(self.edges.iter().map(|e| e.id.0)));
        self.insert_edge(Edge {
            id,
            kind,
            start,
            end,
            controls,
        })?;
        Ok(id)
    }

    pub fn add_line(&mut self, start: VertexId, end: VertexId) -> Result<EdgeId, GraphError> {
        self.add_edge(EdgeKind::Line, start, end, vec![])
    }

    pub fn add_face(&mut self, vertices: Vec<VertexId>, fill: i32) -> Result<FaceId, GraphError> {
        let id = FaceId(next_id(self.faces.iter().map(|f| f.id.0)));
        self.insert_face(Face { id, vertices, fill })?;
        Ok(id)
    }

    pub fn add_constraint(
        &mut self,
        kind: ConstraintKind,
        vertices: Vec<VertexId>,
        edges: Vec<EdgeId>,
        value: f64,
    ) -> Result<ConstraintId, GraphError> {
        let id = ConstraintId(next_id(self.constraints.iter().map(|c| c.id.0)));
        self.insert_constraint(Constraint {
            id,
            kind,
            vertices,
            edges,
            value,
        })?;
        Ok(id)
    }

    /// Inserts a vertex with a caller-chosen id, e.g. while loading a document.
    pub fn insert_vertex(&mut self, vertex: Vertex) -> Result<(), GraphError> {
        check_new_id(vertex.id.0, self.vertices.iter().map(|v| v.id.0))?;
        self.vertices.push(vertex);
        Ok(())
    }

    pub fn insert_edge(&mut self, edge: Edge) -> Result<(), GraphError> {
        check_new_id(edge.id.0, self.edges.iter().map(|e| e.id.0))?;
        self.require_vertices([edge.start, edge.end].iter().chain(&edge.controls))?;
        self.edges.push(edge);
        Ok(())
    }

    pub fn insert_face(&mut self, mut face: Face) -> Result<(), GraphError> {
        check_new_id(face.id.0, self.faces.iter().map(|f| f.id.0))?;
        self.require_vertices(&face.vertices)?;
        if !clean_boundary(&mut face.vertices) {
            return Err(GraphError::DegenerateFace);
        }
        self.faces.push(face);
        Ok(())
    }

    pub fn insert_constraint(&mut self, constraint: Constraint) -> Result<(), GraphError> {
        check_new_id(constraint.id.0, self.constraints.iter().map(|c| c.id.0))?;
        self.require_vertices(&constraint.vertices)?;
        if let Some(id) = constraint.edges.iter().find(|id| self.edge(**id).is_none()) {
            return Err(GraphError::UnknownEdge(*id));
        }
        self.constraints.push(constraint);
        Ok(())
    }

    fn require_vertices<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a VertexId>,
    ) -> Result<(), GraphError> {
        match ids.into_iter().find(|id| self.vertex(**id).is_none()) {
            Some(id) => Err(GraphError::UnknownVertex(*id)),
            None => Ok(()),
        }
    }

    /// Moves a vertex on the page; the model position follows by the same offset.
    pub fn set_position(&mut self, id: VertexId, position: Vec2) -> bool {
        let Some(vertex) = self.vertices.iter_mut().find(|v| v.id == id) else {
            return false;
        };
        vertex.model.x += position.x - vertex.position.x;
        vertex.model.y += position.y - vertex.position.y;
        vertex.position = position;
        true
    }

    pub fn translate(&mut self, delta: Vec2) {
        for vertex in &mut self.vertices {
            vertex.position = vertex.position + delta;
            vertex.model.x += delta.x;
            vertex.model.y += delta.y;
        }
    }

    /// Removes a vertex together with everything that refers to it.
    pub fn remove_vertex(&mut self, id: VertexId) -> bool {
        if self.vertex(id).is_none() {
            return false;
        }
        self.edges
            .retain(|e| e.start != id && e.end != id && !e.controls.contains(&id));
        self.faces.retain(|f| !f.vertices.contains(&id));
        self.vertices.retain(|v| v.id != id);
        self.drop_dangling();
        true
    }

    /// Removes an edge, the faces it bounds and vertices nothing refers to anymore.
    pub fn remove_edge(&mut self, id: EdgeId) -> bool {
        let Some(index) = self.edges.iter().position(|e| e.id == id) else {
            return false;
        };
        let removed = self.edges.remove(index);
        self.faces
            .retain(|f| boundary_index(&f.vertices, removed.start, removed.end).is_none());
        self.drop_dangling();
        true
    }

    pub fn remove_constraint(&mut self, id: ConstraintId) -> bool {
        let before = self.constraints.len();
        self.constraints.retain(|c| c.id != id);
        self.constraints.len() != before
    }

    /// Splits a straight edge at `position` and returns the new vertex.
    pub fn split_edge(&mut self, id: EdgeId, position: Vec2) -> Option<VertexId> {
        let edge = self.edge(id).filter(|e| e.kind == EdgeKind::Line)?.clone();
        let (start, end) = (
            self.vertex(edge.start)?.clone(),
            self.vertex(edge.end)?.clone(),
        );
        let along = end.position - start.position;
        let length_squared = along.dot(along);
        let t = if length_squared <= EPSILON {
            0.0
        } else {
            ((position - start.position).dot(along) / length_squared).clamp(0.0, 1.0)
        };
        let mix = |a: f64, b: f64| a + (b - a) * t;

        let inserted = self.add_vertex(position);
        self.vertices.last_mut()?.model = Vec3 {
            x: mix(start.model.x, end.model.x),
            y: mix(start.model.y, end.model.y),
            z: mix(start.model.z, end.model.z),
        };
        self.edges.iter_mut().find(|e| e.id == id)?.end = inserted;
        self.add_line(inserted, edge.end).ok()?;
        for face in &mut self.faces {
            if let Some(index) = boundary_index(&face.vertices, edge.start, edge.end) {
                face.vertices.insert(index + 1, inserted);
            }
        }
        Some(inserted)
    }

    pub(crate) fn drop_dangling(&mut self) {
        let edges: HashSet<_> = self.edges.iter().map(|e| e.id).collect();
        let vertices: HashSet<_> = self.vertices.iter().map(|v| v.id).collect();
        self.constraints.retain(|c| {
            c.edges.iter().all(|id| edges.contains(id))
                && c.vertices.iter().all(|id| vertices.contains(id))
        });

        let mut used: HashSet<VertexId> = HashSet::new();
        for edge in &self.edges {
            used.extend([edge.start, edge.end]);
            used.extend(&edge.controls);
        }
        used.extend(self.faces.iter().flat_map(|f| &f.vertices));
        used.extend(self.constraints.iter().flat_map(|c| &c.vertices));
        self.vertices.retain(|v| used.contains(&v.id));
    }

    /// Points approximating an edge, ready for drawing.
    pub fn flatten_edge(&self, edge: &Edge) -> Vec<Vec2> {
        let (Some(start), Some(end)) = (self.position(edge.start), self.position(edge.end)) else {
            return vec![];
        };
        let control = |index: usize| edge.controls.get(index).and_then(|id| self.position(*id));
        match (edge.kind, control(0), control(1)) {
            (kind, Some(center), _) if kind.is_circular() => {
                flatten_arc(center, start, end, edge.start == edge.end)
            }
            (EdgeKind::CubicBezier, Some(a), Some(b)) => (0..=CIRCLE_SEGMENTS as usize)
                .map(|i| {
                    let t = i as f64 / CIRCLE_SEGMENTS;
                    let (ab, bc, cd) = (start.lerp(a, t), a.lerp(b, t), b.lerp(end, t));
                    ab.lerp(bc, t).lerp(bc.lerp(cd, t), t)
                })
                .collect(),
            _ => vec![start, end],
        }
    }

    pub fn bounds(&self) -> Option<Bounds> {
        let outline = self.edges.iter().flat_map(|e| self.flatten_edge(e));
        Bounds::of(self.vertices.iter().map(|v| v.position).chain(outline))
    }
}

fn flatten_arc(center: Vec2, start: Vec2, end: Vec2, full_circle: bool) -> Vec<Vec2> {
    let radius = center.distance(start);
    if radius <= EPSILON {
        return vec![start];
    }
    let angle_of = |p: Vec2| (p.y - center.y).atan2(p.x - center.x);
    let from = angle_of(start);
    let sweep = if full_circle {
        TAU
    } else {
        let sweep = angle_of(end) - from;
        if sweep <= 0.0 { sweep + TAU } else { sweep }
    };
    let segments = (CIRCLE_SEGMENTS * sweep / TAU).ceil().max(4.0);
    (0..=segments as usize)
        .map(|i| {
            let angle = from + sweep * i as f64 / segments;
            center + Vec2::new(angle.cos(), angle.sin()) * radius
        })
        .collect()
}

/// Index of the boundary segment that connects `a` and `b` in either direction.
pub(crate) fn boundary_index(vertices: &[VertexId], a: VertexId, b: VertexId) -> Option<usize> {
    (0..vertices.len()).find(|&i| {
        let pair = (vertices[i], vertices[(i + 1) % vertices.len()]);
        pair == (a, b) || pair == (b, a)
    })
}

/// Removes repeated neighbours; returns whether an actual polygon is left.
pub(crate) fn clean_boundary(vertices: &mut Vec<VertexId>) -> bool {
    vertices.dedup();
    if vertices.len() > 1 && vertices.first() == vertices.last() {
        vertices.pop();
    }
    vertices.iter().collect::<HashSet<_>>().len() >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle() -> (GeometryObject, [VertexId; 3], [EdgeId; 3]) {
        let mut object = GeometryObject::new(ObjectId(1));
        let a = object.add_vertex(Vec2::new(0.0, 0.0));
        let b = object.add_vertex(Vec2::new(10.0, 0.0));
        let c = object.add_vertex(Vec2::new(0.0, 10.0));
        let edges = [(a, b), (b, c), (c, a)].map(|(s, e)| object.add_line(s, e).unwrap());
        object.add_face(vec![a, b, c], 128).unwrap();
        (object, [a, b, c], edges)
    }

    #[test]
    fn rejects_dangling_and_duplicate_references() {
        let (mut object, [a, ..], [e, ..]) = triangle();
        let ghost = VertexId(99);
        assert_eq!(
            object.add_line(a, ghost),
            Err(GraphError::UnknownVertex(ghost))
        );
        let copy = object.edge(e).unwrap().clone();
        assert_eq!(object.insert_edge(copy), Err(GraphError::DuplicateId(e.0)));
        assert_eq!(
            object.add_face(vec![a, a, a], 0),
            Err(GraphError::DegenerateFace)
        );
    }

    #[test]
    fn removing_an_edge_drops_face_constraints_and_orphans() {
        let (mut object, [a, b, c], [ab, bc, ca]) = triangle();
        object
            .add_constraint(ConstraintKind::EqualLength, vec![], vec![ab, bc], 0.0)
            .unwrap();
        assert!(object.remove_edge(ab));
        assert!(object.faces().is_empty() && object.constraints().is_empty());
        assert_eq!(object.vertices().len(), 3);
        assert!(object.remove_edge(bc));
        assert!(object.vertex(b).is_none() && object.vertex(a).is_some());
        assert!(object.remove_edge(ca) && object.vertices().is_empty());
        assert!(!object.remove_vertex(c));
    }

    #[test]
    fn splitting_an_edge_keeps_the_face_closed() {
        let (mut object, [a, b, c], [ab, ..]) = triangle();
        let m = object.split_edge(ab, Vec2::new(5.0, 0.0)).unwrap();
        assert_eq!(object.faces()[0].vertices, [a, m, b, c]);
        assert_eq!(object.edges().len(), 4);
        assert_eq!(object.edge(ab).unwrap().end, m);
    }

    #[test]
    fn circle_bounds_cover_the_whole_circle() {
        let mut object = GeometryObject::new(ObjectId(1));
        let center = object.add_vertex(Vec2::new(5.0, 5.0));
        let rim = object.add_vertex(Vec2::new(8.0, 5.0));
        object
            .add_edge(EdgeKind::ConstructionCircle, rim, rim, vec![center])
            .unwrap();
        let bounds = object.bounds().unwrap();
        assert!((bounds.min.x - 2.0).abs() < 1e-9 && (bounds.max.y - 8.0).abs() < 1e-9);
    }
}
