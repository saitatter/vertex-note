// SPDX-License-Identifier: GPL-3.0-or-later
//! `vertexnote:*` attributes that carry a geometry graph on top of plain strokes.

use std::fmt::{Display, Write};
use std::str::FromStr;

use vertex_geometry::{
    Constraint, ConstraintId, ConstraintKind, Edge, EdgeId, EdgeKind, Face, FaceId, GeometryObject,
    ObjectId, Vec2, Vec3, Vertex, VertexFlags, VertexId,
};

pub const NAMESPACE_ATTR: &str = "xmlns:vertexnote";
pub const NAMESPACE_URI: &str = "https://vertexnote.app/xopp/1";
pub const FORMAT_ATTR: &str = "vertexnote:format";
pub const FORMAT_V1: &str = "geometry-v1";
pub const OBJECT_ID_ATTR: &str = "vertexnote:object-id";
pub const VERTICES_ATTR: &str = "vertexnote:vertices";
pub const EDGES_ATTR: &str = "vertexnote:edges";
pub const FACES_ATTR: &str = "vertexnote:faces";
pub const CONSTRAINTS_ATTR: &str = "vertexnote:constraints";
/// Marks further fallback strokes of the preceding geometry object.
pub const FALLBACK_PART_ATTR: &str = "vertexnote:fallback-part";

const EDGE_KINDS: [(EdgeKind, &str); 5] = [
    (EdgeKind::Line, "line"),
    (EdgeKind::Arc, "arc"),
    (EdgeKind::CubicBezier, "cubic-bezier"),
    (EdgeKind::ConstructionLine, "construction-line"),
    (EdgeKind::ConstructionCircle, "construction-circle"),
];

const CONSTRAINT_KINDS: [(ConstraintKind, &str); 10] = [
    (ConstraintKind::Coincident, "coincident"),
    (ConstraintKind::Horizontal, "horizontal"),
    (ConstraintKind::Vertical, "vertical"),
    (ConstraintKind::Parallel, "parallel"),
    (ConstraintKind::Perpendicular, "perpendicular"),
    (ConstraintKind::EqualLength, "equal-length"),
    (ConstraintKind::FixedLength, "fixed-length"),
    (ConstraintKind::FixedAngle, "fixed-angle"),
    (ConstraintKind::Radius, "radius"),
    (ConstraintKind::OnEdge, "on-edge"),
];

fn name_of<K: PartialEq>(table: &[(K, &'static str)], kind: K) -> &'static str {
    table
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("", |(_, name)| name)
}

fn kind_of<K: Copy>(table: &[(K, &str)], name: &str) -> Result<K, String> {
    let entry = table.iter().find(|(_, n)| *n == name);
    entry
        .map(|(kind, _)| *kind)
        .ok_or_else(|| format!("unknown kind \"{name}\""))
}

fn join<T: Display>(ids: &[T]) -> String {
    ids.iter().map(T::to_string).collect::<Vec<_>>().join("|")
}

fn records<T>(items: &[T], mut write: impl FnMut(&mut String, &T)) -> String {
    let mut out = String::new();
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push(';');
        }
        write(&mut out, item);
    }
    out
}

pub fn attributes(object: &GeometryObject) -> [(&'static str, String); 6] {
    // Writing to a String cannot fail. `Display` of f64 is the shortest text that parses back to the same value.
    let vertices = records(object.vertices(), |out, v| {
        let (p, m) = (v.position, v.model);
        let _ = write!(out, "{},{},{},", v.id, p.x, p.y);
        // Versions without 3D support only understand vertices without a model position.
        if (m.x, m.y, m.z) != (p.x, p.y, 0.0) {
            let _ = write!(out, "{},{},{},", m.x, m.y, m.z);
        }
        let _ = write!(out, "{}", v.flags.0);
    });
    let edges = records(object.edges(), |out, e| {
        let kind = name_of(&EDGE_KINDS, e.kind);
        let _ = write!(
            out,
            "{},{kind},{},{},{}",
            e.id,
            e.start,
            e.end,
            join(&e.controls)
        );
    });
    let faces = records(object.faces(), |out, f| {
        let _ = write!(out, "{},{},{}", f.id, join(&f.vertices), f.fill);
    });
    let constraints = records(object.constraints(), |out, c| {
        let kind = name_of(&CONSTRAINT_KINDS, c.kind);
        let (vertices, edges) = (join(&c.vertices), join(&c.edges));
        let _ = write!(out, "{},{kind},{vertices},{edges},{}", c.id, c.value);
    });
    [
        (FORMAT_ATTR, FORMAT_V1.to_owned()),
        (OBJECT_ID_ATTR, object.id.to_string()),
        (VERTICES_ATTR, vertices),
        (EDGES_ATTR, edges),
        (FACES_ATTR, faces),
        (CONSTRAINTS_ATTR, constraints),
    ]
}

fn int<T: FromStr>(text: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("invalid integer \"{text}\""))
}

fn float(text: &str) -> Result<f64, String> {
    let value = text.parse().ok().filter(|v: &f64| v.is_finite());
    value.ok_or_else(|| format!("invalid number \"{text}\""))
}

fn ids<T>(text: &str, wrap: impl Fn(u64) -> T) -> Result<Vec<T>, String> {
    text.split('|')
        .filter(|part| !part.is_empty())
        .map(|part| int(part).map(&wrap))
        .collect()
}

fn each_record(
    text: &str,
    mut read: impl FnMut(&[&str]) -> Result<(), String>,
) -> Result<(), String> {
    text.split(';')
        .filter(|record| !record.is_empty())
        .try_for_each(|record| {
            let fields: Vec<_> = record.split(',').collect();
            read(&fields).map_err(|e| format!("record \"{record}\": {e}"))
        })
}

pub fn parse<'a>(attr: impl Fn(&str) -> Option<&'a str>) -> Result<GeometryObject, String> {
    let attr = |name| attr(name).unwrap_or("");
    if attr(FORMAT_ATTR) != FORMAT_V1 {
        return Err(format!("unsupported format \"{}\"", attr(FORMAT_ATTR)));
    }
    let id: u64 = int(attr(OBJECT_ID_ATTR))?;
    if id == 0 {
        return Err("object id is zero".into());
    }
    let mut object = GeometryObject::new(ObjectId(id));

    each_record(attr(VERTICES_ATTR), |fields| {
        // Files written before faces and 3D positions existed have four fields.
        let (id, x, y, model, flags) = match *fields {
            [id, x, y, flags] => (id, x, y, [x, y, "0"], flags),
            [id, x, y, mx, my, mz, flags] => (id, x, y, [mx, my, mz], flags),
            _ => return Err("wrong number of fields".into()),
        };
        let vertex = Vertex {
            id: VertexId(int(id)?),
            position: Vec2::new(float(x)?, float(y)?),
            model: Vec3 {
                x: float(model[0])?,
                y: float(model[1])?,
                z: float(model[2])?,
            },
            flags: VertexFlags(int(flags)?),
        };
        object.insert_vertex(vertex).map_err(|e| e.to_string())
    })?;
    each_record(attr(EDGES_ATTR), |fields| {
        let [id, kind, start, end, controls] = *fields else {
            return Err("wrong number of fields".into());
        };
        let edge = Edge {
            id: EdgeId(int(id)?),
            kind: kind_of(&EDGE_KINDS, kind)?,
            start: VertexId(int(start)?),
            end: VertexId(int(end)?),
            controls: ids(controls, VertexId)?,
        };
        object.insert_edge(edge).map_err(|e| e.to_string())
    })?;
    each_record(attr(FACES_ATTR), |fields| {
        let [id, vertices, fill] = *fields else {
            return Err("wrong number of fields".into());
        };
        let face = Face {
            id: FaceId(int(id)?),
            vertices: ids(vertices, VertexId)?,
            fill: int(fill)?,
        };
        object.insert_face(face).map_err(|e| e.to_string())
    })?;
    each_record(attr(CONSTRAINTS_ATTR), |fields| {
        let [id, kind, vertices, edges, value] = *fields else {
            return Err("wrong number of fields".into());
        };
        let constraint = Constraint {
            id: ConstraintId(int(id)?),
            kind: kind_of(&CONSTRAINT_KINDS, kind)?,
            vertices: ids(vertices, VertexId)?,
            edges: ids(edges, EdgeId)?,
            value: float(value)?,
        };
        object
            .insert_constraint(constraint)
            .map_err(|e| e.to_string())
    })?;
    Ok(object)
}
