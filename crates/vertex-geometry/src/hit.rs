// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is under the pointer.

use crate::{EdgeId, FaceId, GeometryObject, Vec2, VertexId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Vertex(VertexId),
    Edge(EdgeId),
    Face(FaceId),
}

/// Distance of a point from the line between two others.
pub fn distance_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let along = b - a;
    let length = along.dot(along);
    let t = if length > 0.0 {
        ((p - a).dot(along) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + along * t)
}

/// Whether a point is inside of a closed outline.
pub fn encloses(outline: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    for (index, a) in outline.iter().enumerate() {
        let b = outline[(index + 1) % outline.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

impl GeometryObject {
    pub fn distance_to_edge(&self, id: EdgeId, point: Vec2) -> Option<f64> {
        let line = self.flatten_edge(self.edge(id)?);
        line.windows(2)
            .map(|pair| distance_to_segment(point, pair[0], pair[1]))
            .min_by(f64::total_cmp)
    }

    /// Vertices win over edges, and those over faces.
    pub fn part_at(&self, point: Vec2, radius: f64) -> Option<Part> {
        fn nearest<T>(candidates: impl Iterator<Item = (f64, T)>, radius: f64) -> Option<T> {
            let near = candidates.filter(|(distance, _)| *distance <= radius);
            near.min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, part)| part)
        }
        let vertices = self.vertices.iter();
        let vertices = vertices.map(|v| (v.position.distance(point), Part::Vertex(v.id)));
        let edges = self.edges.iter().filter_map(|e| {
            let distance = self.distance_to_edge(e.id, point)?;
            Some((distance, Part::Edge(e.id)))
        });
        let face = || {
            let mut faces = self.faces.iter().rev().filter(|f| f.fill >= 0);
            let face = faces.find(|face| {
                let ids = face.vertices.iter();
                encloses(
                    &ids.filter_map(|id| self.position(*id)).collect::<Vec<_>>(),
                    point,
                )
            });
            Some(Part::Face(face?.id))
        };
        nearest(vertices, radius)
            .or_else(|| nearest(edges, radius))
            .or_else(face)
    }

    /// The vertices that move along with a part.
    pub fn vertices_of(&self, part: Part) -> Vec<VertexId> {
        match part {
            Part::Vertex(id) => vec![id],
            Part::Edge(id) => self.edge(id).map_or(vec![], |edge| {
                let mut ids = vec![edge.start, edge.end];
                ids.extend(&edge.controls);
                ids.sort_unstable();
                ids.dedup();
                ids
            }),
            Part::Face(id) => self.face(id).map_or(vec![], |face| face.vertices.clone()),
        }
    }

    pub fn contains(&self, part: Part) -> bool {
        match part {
            Part::Vertex(id) => self.vertex(id).is_some(),
            Part::Edge(id) => self.edge(id).is_some(),
            Part::Face(id) => self.face(id).is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectId, rectangle};

    #[test]
    fn small_parts_can_be_hit() {
        let object = rectangle(ObjectId(1), Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0), 9);
        let at = |x, y| object.part_at(Vec2::new(x, y), 1.0);
        assert!(matches!(at(0.5, 0.5), Some(Part::Vertex(_))));
        assert!(matches!(at(5.0, -0.5), Some(Part::Edge(_))));
        assert!(matches!(at(5.0, 5.0), Some(Part::Face(_))));
        assert_eq!(at(5.0, 15.0), None);
        let face = at(5.0, 5.0).unwrap();
        assert_eq!(object.vertices_of(face).len(), 4);
    }
}
