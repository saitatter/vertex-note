// SPDX-License-Identifier: GPL-3.0-or-later
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vertex_geometry::GeometryObject;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const BLACK: Self = Self::hex(0x000000);
    pub const WHITE: Self = Self::hex(0xffffff);

    pub const fn hex(rgb: u32) -> Self {
        Self {
            r: (rgb >> 16) as u8,
            g: (rgb >> 8) as u8,
            b: rgb as u8,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub creator: String,
    /// PNG shown by file managers.
    pub preview: Option<Vec<u8>>,
    pub pdf: Option<PdfSource>,
    pub pages: Vec<Page>,
}

impl Document {
    /// Keeps references intact when a document moves to another directory.
    pub fn rebase(&mut self, from: &Path, to: &Path) {
        if from == to {
            return;
        }
        let pdf = self.pdf.iter_mut().map(|pdf| (&mut pdf.path, pdf.attached));
        let images = self
            .pages
            .iter_mut()
            .filter_map(|page| match &mut page.background {
                Background::Image(image) => Some((&mut image.path, image.attached)),
                _ => None,
            });
        for (path, attached) in pdf.chain(images) {
            if !attached {
                *path = from.join(&path);
            }
        }
    }
}

/// The PDF shared by all pages with a [`Background::Pdf`].
#[derive(Clone, Debug, PartialEq)]
pub struct PdfSource {
    /// Absolute, or relative to the document.
    pub path: PathBuf,
    /// Attached PDFs travel with the document instead of being referenced.
    pub attached: bool,
    /// Contents; `None` if the file could not be read.
    pub data: Option<Arc<Vec<u8>>>,
}

/// Cheap to clone, as the contents are shared: other threads can work on a copy while the page is edited.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    pub background: Background,
    pub background_name: Option<String>,
    pub layers: Vec<Layer>,
}

/// White A4 paper with a single layer.
impl Default for Page {
    fn default() -> Self {
        let background = Background::Solid {
            color: Color::hex(0xffffff),
            style: PaperStyle::Plain,
            config: String::new(),
        };
        Self {
            width: 595.275591,
            height: 841.889764,
            background,
            background_name: None,
            layers: vec![Layer::default()],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Background {
    Solid {
        color: Color,
        style: PaperStyle,
        config: String,
    },
    /// Zero-based page of [`Document::pdf`].
    Pdf {
        page: usize,
    },
    Image(BackgroundImage),
}

#[derive(Clone, Debug, PartialEq)]
pub struct BackgroundImage {
    pub path: PathBuf,
    pub attached: bool,
    pub data: Option<Arc<Vec<u8>>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaperStyle {
    #[default]
    Plain,
    Ruled,
    Lined,
    Staves,
    Graph,
    Dotted,
    IsoDotted,
    IsoGraph,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    pub name: Option<String>,
    pub elements: Vec<Arc<Element>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Element {
    Stroke(Stroke),
    Text(Text),
    Image(Image),
    Tex(Tex),
    Geometry(Geometry),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Pen,
    /// Whiteout.
    Eraser,
    Highlighter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cap {
    #[default]
    Round,
    Butt,
    Square,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub tool: Tool,
    pub color: Color,
    pub width: f64,
    /// Width of every segment; empty for strokes of constant width, otherwise one less than `points`.
    pub widths: Vec<f64>,
    pub points: Vec<[f64; 2]>,
    /// Fill opacity.
    pub fill: Option<u8>,
    pub cap: Cap,
    pub dashes: Vec<f64>,
    pub audio: Option<Audio>,
}

impl Default for Stroke {
    fn default() -> Self {
        Self {
            tool: Tool::Pen,
            color: Color::BLACK,
            width: 1.0,
            widths: vec![],
            points: vec![],
            fill: None,
            cap: Cap::Round,
            dashes: vec![],
            audio: None,
        }
    }
}

/// Position in a recording that was running while the element was created.
#[derive(Clone, Debug, PartialEq)]
pub struct Audio {
    pub file: String,
    pub timestamp_ms: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub text: String,
    pub font: String,
    pub size: f64,
    pub x: f64,
    pub y: f64,
    pub color: Color,
    pub audio: Option<Audio>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub rect: Rect,
    /// Encoded image file.
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tex {
    pub rect: Rect,
    pub source: String,
    /// Rendered formula as PDF or PNG.
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub object: GeometryObject,
    pub color: Color,
    pub width: f64,
}

impl Geometry {
    /// Plain strokes shown by applications that do not know about geometry.
    pub fn fallback_strokes(&self) -> Vec<Stroke> {
        let stroke = |points: Vec<[f64; 2]>, fill| Stroke {
            color: self.color,
            width: self.width,
            points,
            fill,
            ..Stroke::default()
        };
        let object = &self.object;
        let position = |id| object.position(id).map(|p| [p.x, p.y]);
        let faces = object.faces().iter().filter_map(|face| {
            let mut points: Vec<_> = face
                .vertices
                .iter()
                .filter_map(|id| position(*id))
                .collect();
            points.push(*points.first()?);
            Some(stroke(points, u8::try_from(face.fill.min(255)).ok()))
        });
        let edges = object.edges().iter().filter_map(|edge| {
            let points: Vec<_> = object
                .flatten_edge(edge)
                .iter()
                .map(|p| [p.x, p.y])
                .collect();
            (points.len() >= 2).then(|| stroke(points, None))
        });
        faces.chain(edges).collect()
    }
}
