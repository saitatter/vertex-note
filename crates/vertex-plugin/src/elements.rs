// SPDX-License-Identifier: AGPL-3.0-or-later
//! Elements as tables of a script.

use std::sync::Arc;

use mlua::{Error, Result};
use serde::{Deserialize, Serialize};
use vertex_edit::{Transform, frame, transformed};
use vertex_geometry::{GeometryObject, ObjectId, Vec2, VertexId};
use vertex_render::TextRenderer;
use vertex_xopp::{Cap, Color, Element, Geometry, PaperStyle, Stroke, Text, Tool};

const MAX_POINTS: usize = 1_000_000;
/// Nothing sensible is farther away, in page units.
const MAX_LENGTH: f64 = 1e6;
const MAX_WIDTH: f64 = 1000.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

/// Only what suits its kind is set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Shape {
    kind: String,
    /// Number of the element that this one was read from. Keeps what scripts do not know about.
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bounds: Option<Bounds>,
    /// Applied at the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    offset: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cap: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    points: Option<Vec<[f64; 2]>>,
    /// Of every segment, for strokes of varying width.
    #[serde(skip_serializing_if = "Option::is_none")]
    widths: Option<Vec<f64>>,
    /// Opacity from 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    fill: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dashes: Option<Vec<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vertices: Option<Vec<[f64; 2]>>,
    /// Pairs of vertices, which are counted from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    edges: Option<Vec<[usize; 2]>>,
}

fn wrong(message: impl Into<String>) -> Error {
    Error::RuntimeError(message.into())
}

pub fn color_name(Color { r, g, b }: Color) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn parse_color(name: &str) -> Result<Color> {
    let digits = name.strip_prefix('#').filter(|digits| digits.len() == 6);
    let color = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
    color
        .map(Color::hex)
        .ok_or_else(|| wrong(format!("\"{name}\" is not a color like \"#3366cc\"")))
}

pub fn parse_style(name: &str) -> Result<PaperStyle> {
    let style = PaperStyle::from_name(name);
    let known = style.name() == name;
    known
        .then_some(style)
        .ok_or_else(|| wrong(format!("there is no paper \"{name}\"")))
}

/// A length that can be drawn and stored.
fn length(name: &str, value: f64, range: std::ops::RangeInclusive<f64>) -> Result<f64> {
    if range.contains(&value) {
        Ok(value)
    } else {
        Err(wrong(format!("{name} cannot be {value}")))
    }
}

fn places(name: &str, points: &[[f64; 2]]) -> Result<()> {
    if points.len() > MAX_POINTS {
        return Err(wrong(format!("there are too many {name}")));
    }
    let mut values = points.iter().flatten();
    values.try_for_each(|value| length(name, *value, -MAX_LENGTH..=MAX_LENGTH).map(drop))
}

impl Shape {
    pub fn read(element: &Element, source: usize, texts: &mut TextRenderer) -> Self {
        let rect = frame(element, texts);
        let shape = Self {
            source: Some(source),
            bounds: Some(Bounds {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            }),
            ..Self::default()
        };
        match element {
            Element::Stroke(stroke) => Self {
                kind: "stroke".into(),
                color: Some(color_name(stroke.color)),
                width: Some(stroke.width),
                tool: Some(stroke.tool.name().into()),
                cap: Some(stroke.cap.name().into()),
                points: Some(stroke.points.clone()),
                widths: (!stroke.widths.is_empty()).then(|| stroke.widths.clone()),
                fill: stroke.fill.map(|fill| f64::from(fill) / 255.0),
                dashes: (!stroke.dashes.is_empty()).then(|| stroke.dashes.clone()),
                ..shape
            },
            Element::Text(text) => Self {
                kind: "text".into(),
                color: Some(color_name(text.color)),
                text: Some(text.text.clone()),
                font: Some(text.font.clone()),
                size: Some(text.size),
                x: Some(text.x),
                y: Some(text.y),
                ..shape
            },
            Element::Image(_) => Self {
                kind: "image".into(),
                ..shape
            },
            Element::Tex(tex) => Self {
                kind: "formula".into(),
                text: Some(tex.source.clone()),
                ..shape
            },
            Element::Geometry(geometry) => {
                let vertices = geometry.object.vertices();
                let index = |id: VertexId| Some(vertices.iter().position(|v| v.id == id)? + 1);
                let edges = geometry.object.edges().iter();
                let edges = edges.filter_map(|e| Some([index(e.start)?, index(e.end)?]));
                let places = vertices.iter().map(|v| [v.position.x, v.position.y]);
                Self {
                    kind: "geometry".into(),
                    color: Some(color_name(geometry.color)),
                    width: Some(geometry.width),
                    vertices: Some(places.collect()),
                    edges: Some(edges.collect()),
                    ..shape
                }
            }
        }
    }

    pub fn shift(&mut self, [x, y]: [f64; 2]) {
        let [old_x, old_y] = self.offset.unwrap_or_default();
        self.offset = Some([old_x + x, old_y + y]);
        if let Some(bounds) = &mut self.bounds {
            bounds.left += x;
            bounds.right += x;
            bounds.top += y;
            bounds.bottom += y;
        }
    }

    pub fn write(self, sources: &[Arc<Element>]) -> Result<Element> {
        let offset = self.offset.unwrap_or_default();
        places("offset", &[offset])?;
        let source = match self.source {
            Some(source) => {
                let source = sources.get(source).map(|element| &**element);
                Some(source.ok_or_else(|| wrong("source does not refer to an element"))?)
            }
            None => None,
        };
        let element = match (self.kind.as_str(), source) {
            ("stroke", source) => self.stroke(source)?,
            ("text", source) => self.text(source)?,
            ("geometry", source) => self.geometry(source)?,
            ("image" | "formula", Some(source @ (Element::Image(_) | Element::Tex(_)))) => {
                source.clone()
            }
            ("image" | "formula", _) => {
                return Err(wrong("images and formulas can only be moved or deleted"));
            }
            (kind, _) => return Err(wrong(format!("there is no kind \"{kind}\""))),
        };
        Ok(if offset == [0.0, 0.0] {
            element
        } else {
            transformed(&element, Transform::moved(offset))
        })
    }

    fn tint(&self, old: Option<Color>) -> Result<Color> {
        match &self.color {
            Some(color) => parse_color(color),
            None => Ok(old.unwrap_or(Color::BLACK)),
        }
    }

    fn stroke(self, source: Option<&Element>) -> Result<Element> {
        let old = match source {
            Some(Element::Stroke(stroke)) => stroke.clone(),
            _ => Stroke::default(),
        };
        let color = self.tint(Some(old.color))?;
        let points = self.points.unwrap_or(old.points);
        if points.is_empty() {
            return Err(wrong("a stroke needs points"));
        }
        places("points", &points)?;
        let segments = points.len() - 1;
        // Those of other points would not mean anything.
        let widths = self.widths.unwrap_or_default();
        if !widths.is_empty() && widths.len() != segments {
            return Err(wrong(format!("{segments} widths are needed")));
        }
        for width in &widths {
            length("width", *width, 0.0..=MAX_WIDTH)?;
        }
        let dashes = self.dashes.unwrap_or_default();
        for dash in &dashes {
            length("dash", *dash, 0.0..=MAX_LENGTH)?;
        }
        let tool = match self.tool.as_deref() {
            None => old.tool,
            Some("pen") => Tool::Pen,
            Some("highlighter") => Tool::Highlighter,
            Some("eraser") => Tool::Eraser,
            Some(name) => return Err(wrong(format!("there is no tool \"{name}\""))),
        };
        let cap = match self.cap.as_deref() {
            None => old.cap,
            Some("round") => Cap::Round,
            Some("butt") => Cap::Butt,
            Some("square") => Cap::Square,
            Some(name) => return Err(wrong(format!("there is no cap \"{name}\""))),
        };
        let fill = self.fill.map(|fill| length("fill", fill, 0.0..=1.0));
        Ok(Element::Stroke(Stroke {
            tool,
            color,
            width: length("width", self.width.unwrap_or(old.width), 0.0..=MAX_WIDTH)?,
            widths,
            points,
            fill: fill.transpose()?.map(|fill| (fill * 255.0).round() as u8),
            cap,
            // All of them zero would never end.
            dashes: if dashes.iter().sum::<f64>() > 0.0 {
                dashes
            } else {
                vec![]
            },
            audio: old.audio,
        }))
    }

    fn text(self, source: Option<&Element>) -> Result<Element> {
        let old = match source {
            Some(Element::Text(text)) => Some(text),
            _ => None,
        };
        let color = self.tint(old.map(|text| text.color))?;
        let text = self.text.or(old.map(|text| text.text.clone()));
        let font = self.font.or(old.map(|text| text.font.clone()));
        let at = [
            self.x.or(old.map(|text| text.x)).unwrap_or(0.0),
            self.y.or(old.map(|text| text.y)).unwrap_or(0.0),
        ];
        places("position", &[at])?;
        let size = self.size.or(old.map(|text| text.size)).unwrap_or(12.0);
        Ok(Element::Text(Text {
            text: text.ok_or_else(|| wrong("a text needs text"))?,
            font: font.unwrap_or_else(|| "Sans".into()),
            size: length("size", size, 0.5..=MAX_WIDTH)?,
            x: at[0],
            y: at[1],
            color,
            audio: old.and_then(|text| text.audio.clone()),
        }))
    }

    fn geometry(self, source: Option<&Element>) -> Result<Element> {
        let old = match source {
            Some(Element::Geometry(geometry)) => Some(geometry),
            _ => None,
        };
        let color = self.tint(old.map(|geometry| geometry.color))?;
        let width = self.width.or(old.map(|geometry| geometry.width));
        let width = length("width", width.unwrap_or(1.5), 0.0..=MAX_WIDTH)?;
        let vertices = self.vertices.unwrap_or_default();
        places("vertices", &vertices)?;
        let object = match old {
            Some(old) => {
                let mut object = old.object.clone();
                let ids: Vec<_> = object.vertices().iter().map(|vertex| vertex.id).collect();
                if !vertices.is_empty() && vertices.len() != ids.len() {
                    let message = "vertices of existing geometry can only be moved";
                    return Err(wrong(message));
                }
                for (id, [x, y]) in ids.into_iter().zip(vertices) {
                    object.set_position(id, Vec2 { x, y });
                }
                object
            }
            None => build(&vertices, &self.edges.unwrap_or_default())?,
        };
        Ok(Element::Geometry(Geometry {
            object,
            color,
            width,
        }))
    }
}

fn build(vertices: &[[f64; 2]], edges: &[[usize; 2]]) -> Result<GeometryObject> {
    if vertices.len() > 10_000 || edges.len() > 10_000 {
        return Err(wrong("the geometry is too large"));
    }
    if edges.is_empty() {
        return Err(wrong("geometry needs edges"));
    }
    // The number is replaced when it becomes part of a document.
    let mut object = GeometryObject::new(ObjectId(1));
    let ids: Vec<_> = vertices
        .iter()
        .map(|[x, y]| object.add_vertex(Vec2 { x: *x, y: *y }))
        .collect();
    for pair in edges {
        let id = |number: usize| {
            let id = number.checked_sub(1).and_then(|index| ids.get(index));
            id.copied()
                .ok_or_else(|| wrong(format!("there is no vertex {number}")))
        };
        let added = object.add_line(id(pair[0])?, id(pair[1])?);
        added.map_err(|error| wrong(error.to_string()))?;
    }
    Ok(object)
}
