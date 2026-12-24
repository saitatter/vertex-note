// SPDX-License-Identifier: AGPL-3.0-or-later
//! What can be done with the selected parts of a geometry object.

use vertex_geometry::{
    Camera, Constraint, ConstraintId, ConstraintKind, EdgeId, EdgeKind, FaceId, GeometryObject,
    Part, Vec2, Vec3, VertexId, cuboid, solve_pinned,
};
use vertex_xopp::Geometry;

use crate::Session;
use crate::session::Parts;

/// Side length of new boxes, in page units.
const BOX: f64 = 96.0;
const ITERATIONS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Front,
    Top,
    Isometric,
}

pub const CONSTRAINTS: [(ConstraintKind, &str); 10] = [
    (ConstraintKind::Coincident, "Coincident"),
    (ConstraintKind::Horizontal, "Horizontal"),
    (ConstraintKind::Vertical, "Vertical"),
    (ConstraintKind::Parallel, "Parallel"),
    (ConstraintKind::Perpendicular, "Perpendicular"),
    (ConstraintKind::EqualLength, "Equal length"),
    (ConstraintKind::FixedLength, "Fixed length"),
    (ConstraintKind::FixedAngle, "Fixed angle"),
    (ConstraintKind::Radius, "Radius"),
    (ConstraintKind::OnEdge, "On edge"),
];

struct Selected {
    vertices: Vec<VertexId>,
    edges: Vec<EdgeId>,
    faces: Vec<FaceId>,
}

impl Selected {
    fn of(parts: &[Part]) -> Self {
        let mut selected = Self {
            vertices: vec![],
            edges: vec![],
            faces: vec![],
        };
        for part in parts {
            match part {
                Part::Vertex(id) => selected.vertices.push(*id),
                Part::Edge(id) => selected.edges.push(*id),
                Part::Face(id) => selected.faces.push(*id),
            }
        }
        selected
    }

    /// What a constraint would refer to; `None` if the selection does not suit it.
    fn operands(
        &self,
        object: &GeometryObject,
        kind: ConstraintKind,
    ) -> Option<(Vec<VertexId>, Vec<EdgeId>)> {
        let (vertices, edges) = (&self.vertices[..], &self.edges[..]);
        let edge_is = |test: fn(EdgeKind) -> bool| {
            edges
                .iter()
                .all(|id| object.edge(*id).is_some_and(|edge| test(edge.kind)))
        };
        match (kind, vertices, edges) {
            (ConstraintKind::Coincident, [_, _, ..], []) => Some((vertices.to_vec(), vec![])),
            (
                ConstraintKind::Horizontal | ConstraintKind::Vertical | ConstraintKind::FixedLength,
                [a, b],
                [],
            ) => Some((vec![*a, *b], vec![])),
            (
                ConstraintKind::Horizontal | ConstraintKind::Vertical | ConstraintKind::FixedLength,
                [],
                [id],
            ) if edge_is(EdgeKind::is_straight) => {
                let edge = object.edge(*id)?;
                Some((vec![edge.start, edge.end], vec![]))
            }
            (
                ConstraintKind::Parallel
                | ConstraintKind::Perpendicular
                | ConstraintKind::EqualLength,
                [],
                [a, b],
            ) if edge_is(EdgeKind::is_straight) => Some((vec![], vec![*a, *b])),
            (ConstraintKind::FixedAngle, [], [id]) if edge_is(EdgeKind::is_straight) => {
                Some((vec![], vec![*id]))
            }
            (ConstraintKind::Radius, [], [id]) if edge_is(EdgeKind::is_circular) => {
                Some((vec![], vec![*id]))
            }
            (ConstraintKind::OnEdge, [vertex], [id])
                if !object.vertices_of(Part::Edge(*id)).contains(vertex) =>
            {
                Some((vec![*vertex], vec![*id]))
            }
            _ => None,
        }
    }
}

impl Session {
    fn selected(&self) -> Option<(&Parts, &Geometry, Selected)> {
        let parts = self.parts()?;
        let (_, geometry) = self.geometry(parts.page, parts.object)?;
        Some((parts, geometry, Selected::of(&parts.parts)))
    }

    /// The object whose parts are selected.
    pub fn object(&self) -> Option<&GeometryObject> {
        self.selected().map(|(_, geometry, _)| &geometry.object)
    }

    fn edit_parts(&mut self, name: &'static str, edit: impl FnOnce(&mut GeometryObject, Selected)) {
        if let Some(Parts {
            page,
            object,
            parts,
        }) = self.parts().cloned()
        {
            self.edit_geometry(page, object, name, |object| {
                edit(object, Selected::of(&parts));
            });
        }
    }

    pub fn delete_parts(&mut self) -> bool {
        if self.parts().is_none_or(|parts| parts.parts.is_empty()) {
            return false;
        }
        self.edit_parts("Delete", |object, selected| {
            selected.faces.into_iter().for_each(|id| {
                object.remove_face(id);
            });
            selected.edges.into_iter().for_each(|id| {
                object.remove_edge(id);
            });
            selected.vertices.into_iter().for_each(|id| {
                object.remove_vertex(id);
            });
        });
        true
    }

    /// Selects everything about the current object.
    pub fn select_all_parts(&mut self) {
        let Some(object) = self.object() else {
            return;
        };
        let all = object
            .vertices()
            .iter()
            .map(|v| Part::Vertex(v.id))
            .collect();
        if let Some(parts) = self.parts().cloned() {
            self.set_parts(Some(Parts {
                parts: all,
                ..parts
            }));
        }
    }

    /// Makes one vertex out of all that are selected.
    pub fn weld(&mut self) {
        self.edit_parts("Merge vertices", |object, selected| {
            if let [first, rest @ ..] = &selected.vertices[..] {
                for vertex in rest {
                    object.merge_vertex(*vertex, *first);
                }
            }
        });
    }

    /// Lets edges end at the same place without being connected.
    pub fn detach(&mut self) {
        self.edit_parts("Detach", |object, selected| {
            for vertex in selected.vertices {
                object.detach(vertex);
            }
        });
    }

    /// Whether [`Self::fill`] would do something.
    pub fn can_fill(&self) -> bool {
        self.selected().is_some_and(|(_, geometry, selected)| {
            !selected.faces.is_empty()
                || selected.vertices.len() > 2
                || geometry.object.outline(&selected.edges).is_some()
        })
    }

    /// Changes the opacity of faces, or fills the area that is enclosed by edges or vertices.
    pub fn fill(&mut self, opacity: u8) {
        self.edit_parts("Fill", |object, selected| {
            for face in &selected.faces {
                object.set_fill(*face, i32::from(opacity));
            }
            if selected.faces.is_empty() {
                let outline = object.outline(&selected.edges);
                let _ = object.add_face(outline.unwrap_or(selected.vertices), i32::from(opacity));
            }
        });
    }

    /// Divides faces into triangles, or by a line between two selected vertices.
    pub fn divide(&mut self) {
        self.edit_parts("Divide face", |object, selected| {
            for face in &selected.faces {
                object.triangulate(*face);
            }
            if let ([a, b], true) = (&selected.vertices[..], selected.faces.is_empty()) {
                let shared = object
                    .faces()
                    .iter()
                    .find(|face| face.vertices.contains(a) && face.vertices.contains(b));
                if let Some(face) = shared.map(|face| face.id) {
                    object.split_face(face, *a, *b);
                }
            }
        });
    }

    /// Transforms the selected parts around their center. Factors and angle are exact, in contrast to dragging.
    pub fn transform_parts(&mut self, scale: f64, degrees: f64) {
        self.edit_parts("Transform", |object, selected| {
            let edges = selected.edges.iter().map(|id| Part::Edge(*id));
            let faces = selected.faces.iter().map(|id| Part::Face(*id));
            let mut ids = selected.vertices.clone();
            ids.extend(edges.chain(faces).flat_map(|part| object.vertices_of(part)));
            ids.sort_unstable();
            ids.dedup();
            let positions: Vec<_> = ids.iter().filter_map(|id| object.position(*id)).collect();
            let Some(bounds) = vertex_geometry::Bounds::of(positions) else {
                return;
            };
            let center = bounds.min.lerp(bounds.max, 0.5);
            let (sin, cos) = degrees.to_radians().sin_cos();
            object.transform(Some(&ids), |p| {
                let p = (p - center) * scale;
                center + Vec2::new(p.x * cos - p.y * sin, p.x * sin + p.y * cos)
            });
        });
    }

    // Constraints

    /// Constraints that suit what is selected.
    pub fn possible_constraints(&self) -> Vec<ConstraintKind> {
        let Some((_, geometry, selected)) = self.selected() else {
            return vec![];
        };
        CONSTRAINTS
            .iter()
            .map(|(kind, _)| *kind)
            .filter(|kind| selected.operands(&geometry.object, *kind).is_some())
            .collect()
    }

    /// Those with a value hold the current one. Returns whether the constraint could be fulfilled.
    pub fn constrain(&mut self, kind: ConstraintKind) -> bool {
        let mut fulfilled = false;
        self.edit_parts("Add constraint", |object, selected| {
            let Some((vertices, edges)) = selected.operands(object, kind) else {
                return;
            };
            let mut changed = object.clone();
            let Ok(id) = changed.add_constraint(kind, vertices, edges, 0.0) else {
                return;
            };
            let value = changed.constraint(id).and_then(|c| changed.measure(c));
            let _ = changed.set_value(id, value.unwrap_or_default());
            if solve_pinned(&mut changed, &[], ITERATIONS) {
                *object = changed;
                fulfilled = true;
            }
        });
        fulfilled
    }

    /// Constraints of the current object, those of selected parts first.
    pub fn constraints(&self) -> Vec<Constraint> {
        let Some((_, geometry, selected)) = self.selected() else {
            return vec![];
        };
        let mut constraints = geometry.object.constraints().to_vec();
        constraints.sort_by_key(|constraint| {
            let vertex = constraint
                .vertices
                .iter()
                .any(|id| selected.vertices.contains(id));
            let edge = constraint
                .edges
                .iter()
                .any(|id| selected.edges.contains(id));
            !(vertex || edge)
        });
        constraints
    }

    pub fn remove_constraint(&mut self, id: ConstraintId) {
        self.edit_parts("Remove constraint", |object, _| {
            object.remove_constraint(id);
        });
    }

    /// Lengths are in page units, and angles in radians. Returns whether the value is possible.
    pub fn set_constraint(&mut self, id: ConstraintId, value: f64) -> bool {
        let mut fulfilled = false;
        self.edit_parts("Change constraint", |object, _| {
            let mut changed = object.clone();
            if changed.set_value(id, value).is_ok()
                && solve_pinned(&mut changed, &[], ITERATIONS)
                && value.is_finite()
            {
                *object = changed;
                fulfilled = true;
            }
        });
        fulfilled
    }

    // Space

    /// Adds a wireframe box, seen from above.
    pub fn add_box(&mut self, page: usize, [x, y]: [f64; 2]) {
        let size = Vec3 {
            x: BOX,
            y: BOX,
            z: BOX,
        };
        let style = &self.options.pen;
        let fill = style.fill.map_or(-1, i32::from);
        let camera = Camera::isometric(Vec2::new(x, y));
        let id = self.editor.new_object_id();
        let geometry = Geometry {
            object: cuboid(id, size, fill, &camera),
            color: style.color,
            width: style.width,
        };
        self.add_geometry(page, geometry);
        if let Some(page) = self.editor.ids().get(page).copied() {
            self.set_parts(Some(Parts {
                page,
                object: id,
                parts: vec![],
            }));
        }
    }

    /// Shows the object from another side, at the same place.
    pub fn look_from(&mut self, side: Side) {
        self.edit_parts("Change view", |object, _| {
            let camera = camera(object, side);
            object.project(&camera);
        });
    }

    /// Moves the selected vertices in depth. Flat objects become spatial that way, and are shown from above.
    pub fn move_in_depth(&mut self, distance: f64) {
        self.edit_parts("Move in depth", |object, selected| {
            let camera = camera(object, Side::Isometric);
            let edges = selected.edges.into_iter().map(Part::Edge);
            let faces = selected.faces.into_iter().map(Part::Face);
            let mut ids = selected.vertices;
            ids.extend(edges.chain(faces).flat_map(|part| object.vertices_of(part)));
            ids.sort_unstable();
            ids.dedup();
            if ids.is_empty() {
                return;
            }
            for id in ids {
                if let Some(mut model) = object.vertex(id).map(|vertex| vertex.model) {
                    model.z += distance;
                    object.set_model(id, model, &camera);
                }
            }
            object.project(&camera);
        });
    }

    /// Adds a vertex that is connected with the selected ones, and moves it in depth.
    pub fn extrude(&mut self, depth: f64) {
        self.edit_parts("Extrude", |object, selected| {
            let camera = camera(object, Side::Isometric);
            let faces = selected.faces.first();
            let outline = faces
                .and_then(|id| object.face(*id))
                .map(|face| (face.vertices.clone(), face.fill))
                .or_else(|| Some((object.outline(&selected.edges)?, -1)));
            let closed = outline.is_some();
            let (base, fill) = outline.unwrap_or((selected.vertices, -1));
            let copies: Vec<_> = base
                .iter()
                .filter_map(|id| {
                    let mut model = object.vertex(*id)?.model;
                    model.z += depth;
                    Some(object.add_vertex_3d(model, &camera))
                })
                .collect();
            for (a, b) in base.iter().zip(&copies) {
                let _ = object.add_line(*a, *b);
            }
            if closed {
                for index in 0..copies.len() {
                    let next = (index + 1) % copies.len();
                    let _ = object.add_line(copies[index], copies[next]);
                    if fill >= 0 {
                        let side = vec![base[index], base[next], copies[next], copies[index]];
                        let _ = object.add_face(side, fill);
                    }
                }
                if fill >= 0 {
                    let _ = object.add_face(copies, fill);
                }
            }
            object.project(&camera);
        });
    }
}

/// Looks at the object in a way that its center stays where it is.
fn camera(object: &GeometryObject, side: Side) -> Camera {
    let count = object.vertices().len().max(1) as f64;
    let mut page = Vec2::default();
    let mut model = Vec3::default();
    for vertex in object.vertices() {
        page = page + vertex.position * (1.0 / count);
        model.x += vertex.model.x / count;
        model.y += vertex.model.y / count;
        model.z += vertex.model.z / count;
    }
    let camera = match side {
        Side::Front => Camera::front,
        Side::Top => Camera::top,
        Side::Isometric => Camera::isometric,
    }(Vec2::default());
    Camera {
        origin: page - camera.project(model),
        ..camera
    }
}
