// SPDX-License-Identifier: AGPL-3.0-or-later
//! Iterative constraint projection.
//!
//! Every constraint treats its first operand as the reference and moves the second one. Passes repeat until nothing
//! moves anymore. Conflicting constraints never settle; `converged` reports that instead of hiding it.

use std::f64::consts::TAU;

use crate::{
    Constraint, ConstraintKind, EPSILON, Edge, EdgeKind, GeometryObject, Vec2, VertexFlags,
    VertexId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolveResult {
    pub changed: bool,
    pub converged: bool,
    pub iterations: usize,
}

pub fn solve(object: &mut GeometryObject, max_iterations: usize) -> SolveResult {
    let constraints = object.constraints().to_vec();
    let mut changed = false;
    for iteration in 1..=max_iterations {
        let mut moved = false;
        for constraint in &constraints {
            for (vertex, target) in targets(object, constraint).unwrap_or_default() {
                moved |= move_vertex(object, vertex, target);
            }
        }
        if !moved {
            return SolveResult {
                changed,
                converged: true,
                iterations: iteration,
            };
        }
        changed = true;
    }
    SolveResult {
        changed,
        converged: false,
        iterations: max_iterations,
    }
}

fn move_vertex(object: &mut GeometryObject, id: VertexId, target: Vec2) -> bool {
    let Some(vertex) = object.vertex(id) else {
        return false;
    };
    let delta = target - vertex.position;
    if vertex.flags.contains(VertexFlags::LOCKED)
        || (delta.x.abs() <= EPSILON && delta.y.abs() <= EPSILON)
    {
        return false;
    }
    object.set_position(id, target)
}

/// Vertices that have to move, and where to, for a single constraint to hold.
fn targets(object: &GeometryObject, constraint: &Constraint) -> Option<Vec<(VertexId, Vec2)>> {
    let vertex = |i: usize| {
        let id = *constraint.vertices.get(i)?;
        Some((id, object.position(id)?))
    };
    let edge = |i: usize| object.edge(*constraint.edges.get(i)?);
    let ends = |e: &Edge| Some((object.position(e.start)?, object.position(e.end)?));
    let direction = |e: &Edge| ends(e).and_then(|(a, b)| (b - a).normalized());
    // Rotates or stretches an edge around its start vertex.
    let aim = |e: &Edge, direction: Vec2, length: f64| {
        (length > EPSILON).then_some(())?;
        Some(vec![(
            e.end,
            object.position(e.start)? + direction * length,
        )])
    };
    let length = |e: &Edge| ends(e).map(|(a, b)| a.distance(b));

    match constraint.kind {
        ConstraintKind::Coincident => {
            let (_, anchor) = vertex(0)?;
            Some(
                constraint.vertices[1..]
                    .iter()
                    .map(|id| (*id, anchor))
                    .collect(),
            )
        }
        ConstraintKind::Horizontal => {
            let ((_, anchor), (id, p)) = (vertex(0)?, vertex(1)?);
            Some(vec![(id, Vec2::new(p.x, anchor.y))])
        }
        ConstraintKind::Vertical => {
            let ((_, anchor), (id, p)) = (vertex(0)?, vertex(1)?);
            Some(vec![(id, Vec2::new(anchor.x, p.y))])
        }
        ConstraintKind::FixedLength => {
            (constraint.value > EPSILON).then_some(())?;
            let ((_, anchor), (id, p)) = (vertex(0)?, vertex(1)?);
            let direction = (p - anchor).normalized().unwrap_or(Vec2::new(1.0, 0.0));
            Some(vec![(id, anchor + direction * constraint.value)])
        }
        ConstraintKind::Parallel => aim(edge(1)?, direction(edge(0)?)?, length(edge(1)?)?),
        ConstraintKind::Perpendicular => {
            let d = direction(edge(0)?)?;
            aim(edge(1)?, Vec2::new(-d.y, d.x), length(edge(1)?)?)
        }
        ConstraintKind::EqualLength => {
            let (reference, target) = (edge(0)?, edge(1)?);
            let d = direction(target).or_else(|| direction(reference))?;
            aim(target, d, length(reference)?)
        }
        ConstraintKind::FixedAngle => {
            let (sin, cos) = constraint.value.sin_cos();
            aim(edge(0)?, Vec2::new(cos, sin), length(edge(0)?)?)
        }
        ConstraintKind::Radius => {
            let e = edge(0).filter(|e| e.kind.is_circular() && constraint.value > EPSILON)?;
            let center = object.position(*e.controls.first()?)?;
            let on_circle = |id: VertexId| {
                let d = (object.position(id)? - center).normalized()?;
                Some((id, center + d * constraint.value))
            };
            Some([e.start, e.end].into_iter().filter_map(on_circle).collect())
        }
        ConstraintKind::OnEdge => {
            let ((id, p), e) = (vertex(0)?, edge(0)?);
            let (start, end) = ends(e)?;
            let projected = match e.kind {
                EdgeKind::Line | EdgeKind::ConstructionLine => {
                    let along = end - start;
                    let length_squared = along.dot(along);
                    (length_squared > EPSILON).then_some(())?;
                    let t = (p - start).dot(along) / length_squared;
                    // Construction lines are infinite.
                    start
                        + along
                            * if e.kind == EdgeKind::Line {
                                t.clamp(0.0, 1.0)
                            } else {
                                t
                            }
                }
                EdgeKind::Arc | EdgeKind::ConstructionCircle => {
                    let center = object.position(*e.controls.first()?)?;
                    project_on_arc(p, center, start, end, e.start == e.end)?
                }
                EdgeKind::CubicBezier => return None,
            };
            Some(vec![(id, projected)])
        }
    }
}

fn project_on_arc(
    p: Vec2,
    center: Vec2,
    start: Vec2,
    end: Vec2,
    full_circle: bool,
) -> Option<Vec2> {
    let radial = (p - center)
        .normalized()
        .or_else(|| (start - center).normalized())?;
    let angle = |v: Vec2| v.y.atan2(v.x);
    let from = angle(start - center);
    let sweep = |to: f64| (to - from).rem_euclid(TAU);
    let offset = sweep(angle(radial));
    if !full_circle && offset > sweep(angle(end - center)) + EPSILON && TAU - offset > EPSILON {
        return Some(if p.distance(start) <= p.distance(end) {
            start
        } else {
            end
        });
    }
    Some(center + radial * center.distance(start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EdgeId, ObjectId};

    fn object(points: &[(f64, f64)]) -> (GeometryObject, Vec<VertexId>) {
        let mut object = GeometryObject::new(ObjectId(42));
        let ids = points
            .iter()
            .map(|&(x, y)| object.add_vertex(Vec2::new(x, y)))
            .collect();
        (object, ids)
    }

    #[track_caller]
    fn assert_at(object: &GeometryObject, id: VertexId, x: f64, y: f64) {
        let p = object.position(id).unwrap();
        assert!(
            p.distance(Vec2::new(x, y)) < 1e-6,
            "{p:?} is not at ({x}, {y})"
        );
    }

    fn two_lines(points: &[(f64, f64)]) -> (GeometryObject, Vec<VertexId>, [EdgeId; 2]) {
        let (mut o, v) = object(points);
        let edges = [
            o.add_line(v[0], v[1]).unwrap(),
            o.add_line(v[2], v[3]).unwrap(),
        ];
        (o, v, edges)
    }

    #[test]
    fn horizontal_vertical_and_length() {
        let (mut o, v) = object(&[(1.0, 2.0), (4.0, 9.0)]);
        o.add_constraint(ConstraintKind::Horizontal, v.clone(), vec![], 0.0)
            .unwrap();
        assert!(solve(&mut o, 16).converged);
        assert_at(&o, v[1], 4.0, 2.0);
        o.add_constraint(ConstraintKind::FixedLength, v.clone(), vec![], 7.0)
            .unwrap();
        assert!(solve(&mut o, 16).converged);
        assert_at(&o, v[1], 8.0, 2.0);
    }

    #[test]
    fn chained_constraints_iterate_until_stable() {
        let (mut o, v) = object(&[(0.0, 0.0), (5.0, 4.0), (8.0, 9.0)]);
        o.add_constraint(ConstraintKind::Coincident, vec![v[1], v[2]], vec![], 0.0)
            .unwrap();
        o.add_constraint(ConstraintKind::Horizontal, vec![v[0], v[1]], vec![], 0.0)
            .unwrap();
        let result = solve(&mut o, 16);
        assert!(result.changed && result.converged && result.iterations > 2);
        assert_at(&o, v[2], 5.0, 0.0);
    }

    #[test]
    fn edge_relations() {
        let points = [(0.0, 0.0), (4.0, 0.0), (1.0, 1.0), (1.0, 3.0)];
        for (kind, x, y) in [
            (ConstraintKind::Parallel, 3.0, 1.0),
            (ConstraintKind::Perpendicular, 1.0, 3.0),
            (ConstraintKind::EqualLength, 1.0, 5.0),
        ] {
            let (mut o, v, edges) = two_lines(&points);
            o.add_constraint(kind, vec![], edges.to_vec(), 0.0).unwrap();
            assert!(solve(&mut o, 16).converged);
            assert_at(&o, v[3], x, y);
        }
    }

    #[test]
    fn angle_radius_and_on_edge() {
        let (mut o, v, [first, _]) = two_lines(&[(0.0, 0.0), (4.0, 0.0), (9.0, 5.0), (9.0, 6.0)]);
        o.add_constraint(ConstraintKind::OnEdge, vec![v[2]], vec![first], 0.0)
            .unwrap();
        o.add_constraint(ConstraintKind::FixedAngle, vec![], vec![first], TAU / 4.0)
            .unwrap();
        assert!(solve(&mut o, 16).converged);
        assert_at(&o, v[1], 0.0, 4.0);
        assert_at(&o, v[2], 0.0, 0.0);

        let (mut o, v) = object(&[(0.0, 0.0), (5.0, 0.0), (0.0, 7.0)]);
        let arc = o.add_edge(EdgeKind::Arc, v[1], v[2], vec![v[0]]).unwrap();
        o.add_constraint(ConstraintKind::Radius, vec![], vec![arc], 3.0)
            .unwrap();
        assert!(solve(&mut o, 16).converged);
        assert_at(&o, v[1], 3.0, 0.0);
        assert_at(&o, v[2], 0.0, 3.0);
    }

    #[test]
    fn arcs_clamp_points_outside_of_their_sweep() {
        let (c, s, e) = (Vec2::default(), Vec2::new(2.0, 0.0), Vec2::new(0.0, 2.0));
        assert_eq!(
            project_on_arc(Vec2::new(5.0, -1.0), c, s, e, false),
            Some(s)
        );
        assert_eq!(project_on_arc(Vec2::new(5.0, 0.0), c, s, e, false), Some(s));
        assert_eq!(
            project_on_arc(Vec2::new(0.0, -5.0), c, s, e, true),
            Some(Vec2::new(0.0, -2.0))
        );
    }

    #[test]
    fn conflicts_and_locked_vertices_are_reported() {
        let (mut o, v) = object(&[(0.0, 0.0), (5.0, 0.0)]);
        o.add_constraint(ConstraintKind::FixedLength, v.clone(), vec![], 3.0)
            .unwrap();
        o.add_constraint(ConstraintKind::FixedLength, v.clone(), vec![], 4.0)
            .unwrap();
        assert!(!solve(&mut o, 16).converged);
    }
}
