// SPDX-License-Identifier: AGPL-3.0-or-later
//! Connects the pointer with the document: what the tools do, and what is shown meanwhile.

use std::sync::Arc;
use std::time::Instant;

use vertex_geometry::{
    EdgeKind, GeometryObject, Grid, ObjectId, Part, SnapIndex, SnapTarget, Vec2, arc, circle,
    polyline, rectangle, segment,
};
use vertex_render::TextRenderer;
use vertex_xopp::{Audio, Color, Element, Geometry, Rect, Stroke, Text, Tool as InkTool};

use crate::select::{Layers, frame, union};
use crate::smooth::smooth;
use crate::transform::{Freedom, Transform, corners, transformed};
use crate::{
    Draft, Editor, EraserMode, Options, PageId, Position, Recognize, Selection, Tool, Word, cut,
    handwriting, recognize, shape,
};

type Point = [f64; 2];

/// Smaller strokes are not taken for shapes, in page units.
/// Pixels.
pub const GRAB: f64 = 6.0;
const MIN_SHAPE: f64 = 40.0;
/// How far the pointer snaps, in units of [`Session::grab`].
const SNAP: f64 = 1.5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointer {
    pub page: usize,
    pub at: Point,
    pub pressure: Option<f64>,
    /// The other end of the pen is used, whatever the tool is.
    pub eraser: bool,
    pub shift: bool,
    pub control: bool,
    /// Turns snapping off.
    pub alt: bool,
    pub clicks: usize,
}

/// Where the frame of a selection can be grabbed. The numbers are -1, 0, or 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Inside,
    Border(i8, i8),
    Rotate,
}

/// Selected elements.
#[derive(Clone, Debug)]
pub struct Chosen {
    pub selection: Selection,
    pub frame: Rect,
    pub freedom: Freedom,
    /// Where the elements are shown. They only change once the pointer is released.
    pub transform: Transform,
}

/// Selected parts of a geometry object.
#[derive(Clone, Debug, PartialEq)]
pub struct Parts {
    pub page: PageId,
    pub object: ObjectId,
    pub parts: Vec<Part>,
}

/// A text that is being typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Typing {
    pub page: PageId,
    pub text: Text,
    /// What is replaced.
    pub original: Option<Arc<Element>>,
}

enum Gesture {
    None,
    Write(Draft),
    Erase {
        page: usize,
        last: Point,
    },
    /// Outline of a selection. Has two points for rectangles.
    Select {
        page: usize,
        points: Vec<Point>,
        add: bool,
    },
    Transform {
        page: usize,
        handle: Handle,
        start: Point,
        /// Only up and down.
        vertical: bool,
    },
    Path {
        page: usize,
        points: Vec<Point>,
        /// Where the pointer is.
        next: Point,
        pressed: bool,
    },
    Geometry {
        page: usize,
        start: Point,
        /// How the object looks right now.
        preview: Box<Geometry>,
        target: Option<SnapTarget>,
        moved: bool,
    },
}

/// Drawn on top of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    /// Ink that is not part of the document yet.
    pub strokes: Vec<Stroke>,
    /// Outlines of what is selected, or about to be.
    pub outlines: Vec<Vec<Point>>,
    pub handles: Vec<Point>,
    pub vertices: Vec<Point>,
    /// Lines and points that stand out.
    pub highlighted: Vec<Vec<Point>>,
    pub snap: Option<SnapTarget>,
}

/// An open document with everything that is needed to edit it.
pub struct Session {
    pub editor: Editor,
    pub options: Options,
    /// How close the pointer has to be to something, in page units: the size of [`GRAB`] pixels.
    pub grab: f64,
    /// The recording that new elements are linked with, and when it started.
    pub recording: Option<(String, Instant)>,
    tool: Tool,
    texts: Option<TextRenderer>,
    gesture: Gesture,
    chosen: Option<Chosen>,
    parts: Option<Parts>,
    typing: Option<Typing>,
    snap: Option<(usize, SnapTarget)>,
    index: Option<((PageId, u64), SnapIndex)>,
    /// Strokes of the laser pointer that are still visible.
    vanishing: Vec<(PageId, Stroke, Instant)>,
    /// Strokes that may be handwriting, and were not read yet.
    written: Option<Selection>,
}

fn vec2([x, y]: Point) -> Vec2 {
    Vec2::new(x, y)
}

fn distance(a: Point, b: Point) -> f64 {
    vec2(a).distance(vec2(b))
}

/// Turns a line to the nearest multiple of `step` degrees, if it is not further away than `tolerance`.
fn straighten(from: Point, to: Point, step: f64, tolerance: f64) -> Point {
    let angle = (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees();
    let target = (angle / step).round() * step;
    if (angle - target).abs() > tolerance {
        return to;
    }
    let (sin, cos) = target.to_radians().sin_cos();
    let length = (to[0] - from[0]) * cos + (to[1] - from[1]) * sin;
    [from[0] + length * cos, from[1] + length * sin]
}

impl Session {
    pub fn new(editor: Editor, options: Options, tool: Tool) -> Self {
        Self {
            editor,
            options,
            grab: GRAB,
            recording: None,
            tool,
            texts: None,
            gesture: Gesture::None,
            chosen: None,
            parts: None,
            typing: None,
            snap: None,
            index: None,
            vanishing: vec![],
            written: None,
        }
    }

    pub fn tool(&self) -> Tool {
        self.tool
    }

    pub fn set_tool(&mut self, tool: Tool) {
        if tool != self.tool {
            self.cancel();
            if !tool.selects() {
                self.chosen = None;
            }
            if tool != Tool::EditGeometry {
                self.parts = None;
            }
            self.tool = tool;
        }
    }

    pub fn texts(&mut self) -> &mut TextRenderer {
        self.texts.get_or_insert_with(TextRenderer::new)
    }

    fn layers(&self) -> Layers {
        if self.options.all_layers {
            Layers::Visible
        } else {
            Layers::Current
        }
    }

    /// The page that the pointer belongs to until it is released.
    pub fn captured(&self) -> Option<usize> {
        match &self.gesture {
            Gesture::None => None,
            Gesture::Write(draft) => Some(draft.page),
            Gesture::Erase { .. } => None,
            Gesture::Select { page, .. }
            | Gesture::Transform { page, .. }
            | Gesture::Path { page, .. }
            | Gesture::Geometry { page, .. } => Some(*page),
        }
    }

    pub fn is_busy(&self) -> bool {
        !matches!(self.gesture, Gesture::None)
    }

    // Snapping

    fn snap_index(&mut self, page: usize) -> Option<&SnapIndex> {
        let id = *self.editor.ids().get(page)?;
        let key = (id, self.editor.revision());
        if self
            .index
            .as_ref()
            .is_none_or(|(current, _)| *current != key)
        {
            let layers = self.editor.pages()[page].layers.iter();
            let elements = layers
                .filter(|layer| layer.visible)
                .flat_map(|layer| &layer.elements);
            let objects = elements.filter_map(|element| match &**element {
                Element::Geometry(geometry) => Some(&geometry.object),
                _ => None,
            });
            self.index = Some((key, SnapIndex::new(objects)));
        }
        self.index.as_ref().map(|(_, index)| index)
    }

    /// The point that is meant by the position of the pointer. `except` does not attract it.
    fn snapped(&mut self, pointer: &Pointer, except: &dyn Fn(&SnapTarget) -> bool) -> Point {
        self.snap = None;
        if pointer.alt {
            return pointer.at;
        }
        let grid = self.options.snap_grid.then(|| Grid {
            spacing: Vec2::new(self.options.grid, self.options.grid),
            offset: Vec2::default(),
        });
        let radius = self.grab * SNAP;
        let point = vec2(pointer.at);
        let geometry = self.options.snap_geometry;
        let Some(index) = self.snap_index(pointer.page) else {
            return pointer.at;
        };
        let target = index.snap_except(point, radius, None, |target| !geometry || except(target));
        // The grid is everywhere, so there is no distance to it.
        let target = target.or_else(|| grid.map(|grid| grid.nearest(point)));
        self.snap = target.map(|target| (pointer.page, target));
        target.map_or(pointer.at, |target| [target.point.x, target.point.y])
    }

    fn anything(_: &SnapTarget) -> bool {
        false
    }

    /// Shows where a tool would start.
    pub fn hover(&mut self, pointer: Pointer) {
        match &self.gesture {
            Gesture::None if self.tool.points().is_some() => {
                self.snapped(&pointer, &Self::anything);
            }
            Gesture::Path { .. } => self.drag(pointer),
            _ => self.snap = None,
        }
    }

    // Pointer

    pub fn press(&mut self, pointer: Pointer) {
        if let Gesture::Path { .. } = self.gesture {
            if pointer.clicks > 1 {
                return self.finish_path();
            }
            return self.add_point(pointer, true);
        }
        self.cancel();
        if pointer.page >= self.editor.pages().len() {
            return;
        }
        let page = pointer.page;
        let tool = if pointer.eraser {
            Tool::Eraser
        } else {
            self.tool
        };
        match tool {
            Tool::Eraser if self.options.eraser != EraserMode::Whiteout => {
                self.editor.begin_group();
                self.erase(page, pointer.at, pointer.at);
                self.gesture = Gesture::Erase {
                    page,
                    last: pointer.at,
                };
            }
            Tool::Pen | Tool::Highlighter | Tool::Eraser | Tool::Laser | Tool::Recognizer => {
                self.start_writing(tool, &pointer)
            }
            Tool::SelectRectangle | Tool::SelectLasso | Tool::SelectObject => {
                self.press_selecting(&pointer);
            }
            Tool::VerticalSpace => self.start_making_space(&pointer),
            Tool::EditGeometry => self.press_geometry(&pointer),
            _ if tool.points().is_some() => {
                self.gesture = Gesture::Path {
                    page,
                    points: vec![],
                    next: pointer.at,
                    pressed: true,
                };
                self.add_point(pointer, true);
            }
            _ => {}
        }
    }

    pub fn drag(&mut self, pointer: Pointer) {
        match &mut self.gesture {
            Gesture::None => {}
            Gesture::Write(draft) => {
                let pressure = pointer.pressure.filter(|_| self.options.pressure);
                draft.push(pointer.at, pressure);
            }
            Gesture::Erase { page, last } => {
                let from = if *page == pointer.page {
                    *last
                } else {
                    pointer.at
                };
                (*page, *last) = (pointer.page, pointer.at);
                self.erase(pointer.page, from, pointer.at);
            }
            Gesture::Select { points, .. } => {
                if self.tool == Tool::SelectLasso {
                    points.push(pointer.at);
                } else {
                    points.truncate(1);
                    points.push(pointer.at);
                }
            }
            Gesture::Transform { .. } => self.drag_selection(&pointer),
            Gesture::Path { .. } => {
                let point = self.path_point(&pointer);
                if let Gesture::Path { next, .. } = &mut self.gesture {
                    *next = point;
                }
            }
            Gesture::Geometry { .. } => self.drag_geometry(&pointer),
        }
    }

    /// `over` is the pointer relative to the page below it, which may be another one than where it was pressed.
    pub fn release(&mut self, over: Option<Pointer>) {
        self.snap = None;
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::None => {}
            Gesture::Write(draft) => self.finish_writing(draft),
            Gesture::Erase { .. } => self.editor.end_group(),
            Gesture::Select { page, points, add } => self.finish_selecting(page, points, add),
            Gesture::Transform { page, start, .. } => self.finish_transform(page, start, over),
            Gesture::Path {
                page, points, next, ..
            } => {
                let far = points
                    .last()
                    .is_some_and(|last| distance(*last, next) > self.grab);
                self.gesture = Gesture::Path {
                    page,
                    points,
                    next,
                    pressed: false,
                };
                if far {
                    self.push_point(next);
                }
            }
            Gesture::Geometry {
                page,
                preview,
                target,
                moved,
                ..
            } => {
                if moved {
                    self.finish_geometry(page, *preview, target);
                }
            }
        }
    }

    /// Stops what the pointer is doing, without an effect.
    pub fn cancel(&mut self) {
        self.snap = None;
        if let Some(chosen) = &mut self.chosen {
            chosen.transform = Transform::default();
        }
        if let Gesture::Erase { .. } = self.gesture {
            self.editor.end_group();
        }
        self.gesture = Gesture::None;
    }

    /// Returns whether there was something to leave.
    pub fn escape(&mut self) -> bool {
        if let Gesture::Path { points, .. } = &self.gesture
            && self.tool.points() == Some(usize::MAX)
            && points.len() > 1
        {
            self.finish_path();
            return true;
        }
        if self.is_busy() {
            self.cancel();
            return true;
        }
        let selected = self.chosen.take().is_some();
        self.parts.take().is_some() || selected
    }

    // Writing

    fn audio(&self) -> Option<Audio> {
        let (file, start) = self.recording.as_ref()?;
        Some(Audio {
            file: file.clone(),
            timestamp_ms: start.elapsed().as_millis() as u64,
        })
    }

    fn start_writing(&mut self, tool: Tool, pointer: &Pointer) {
        let style = self.options.style(tool);
        let (ink, color, width) = match tool {
            Tool::Highlighter => (InkTool::Highlighter, style.color, style.width),
            Tool::Eraser => (
                InkTool::Eraser,
                Color::WHITE,
                2.0 * self.options.eraser_radius,
            ),
            _ => (InkTool::Pen, style.color, style.width),
        };
        let pressure = pointer
            .pressure
            .filter(|_| self.options.pressure && tool == Tool::Pen);
        let mut draft = Draft::new(pointer.page, ink, color, width, pointer.at, pressure);
        if tool != Tool::Eraser {
            draft.stroke.fill = style.fill;
            draft.stroke.dashes.clone_from(&style.dashes);
        }
        draft.stroke.audio = self.audio();
        self.gesture = Gesture::Write(draft);
    }

    fn finish_writing(&mut self, draft: Draft) {
        let (page, mut stroke) = draft.finish();
        match self.tool {
            Tool::Laser => {
                if let Some(id) = self.editor.ids().get(page) {
                    self.vanishing.push((*id, stroke, Instant::now()));
                }
                return;
            }
            Tool::Recognizer => {
                let wanted = self.options.recognize;
                let shape = (wanted != Recognize::Text)
                    .then(|| recognize(&stroke.points, MIN_SHAPE))
                    .flatten();
                if let Some(points) = shape {
                    (stroke.points, stroke.widths) = (points, vec![]);
                } else if wanted != Recognize::Shapes {
                    self.smooth(&mut stroke);
                    let element = Arc::new(Element::Stroke(stroke));
                    self.remember_written(page, element.clone());
                    return self.editor.add(page, "Write", vec![element]);
                }
            }
            Tool::Pen | Tool::Highlighter => self.smooth(&mut stroke),
            _ => {}
        }
        self.editor
            .add(page, "Write", vec![Arc::new(Element::Stroke(stroke))]);
    }

    fn smooth(&self, stroke: &mut Stroke) {
        if self.options.smooth {
            smooth(stroke, self.grab / GRAB);
        }
    }

    fn remember_written(&mut self, page: usize, element: Arc<Element>) {
        let Some(id) = self.editor.ids().get(page).copied() else {
            return;
        };
        let written = self.written.take().filter(|written| written.page == id);
        let mut written = written.unwrap_or(Selection {
            page: id,
            elements: vec![],
        });
        written.elements.push(element);
        self.written = Some(written);
    }

    /// What was written with the recognizer since the last time, and is still there.
    pub fn take_written(&mut self) -> Option<Selection> {
        let Selection { page, mut elements } = self.written.take()?;
        elements.retain(|element| {
            let elements = vec![element.clone()];
            self.editor.is_valid(&Selection { page, elements })
        });
        (!elements.is_empty()).then_some(Selection { page, elements })
    }

    /// Replaces strokes by the words that were read from them. Undoing brings them back.
    pub fn replace_written(&mut self, written: &Selection, words: &[Word]) -> Option<Selection> {
        let page = self.editor.index_of(written.page)?;
        if !self.editor.is_valid(written) {
            return None;
        }
        let renderer = self.texts.get_or_insert_with(TextRenderer::new);
        let texts = handwriting::texts(words, &written.elements, &self.options.font, renderer);
        if texts.is_empty() {
            return None;
        }
        let read = words.iter().flat_map(|word| &word.strokes);
        let read = read.filter_map(|index| written.elements.get(*index).cloned());
        let read = Selection {
            page: written.page,
            elements: read.collect(),
        };
        let texts: Vec<_> = texts
            .into_iter()
            .map(|t| Arc::new(Element::Text(t)))
            .collect();
        self.editor.begin_group();
        self.editor.add(page, "Convert to text", texts.clone());
        self.editor.delete_as("Convert to text", &read);
        self.editor.end_group();
        self.forget_missing();
        Some(Selection {
            page: written.page,
            elements: texts,
        })
    }

    /// Strokes of the laser pointer, and how visible they still are.
    pub fn laser(&mut self, page: PageId) -> Vec<(Stroke, f32)> {
        const VISIBLE: f32 = 1.5;
        self.vanishing
            .retain(|(.., end)| end.elapsed().as_secs_f32() < VISIBLE);
        let strokes = self.vanishing.iter().filter(|(id, ..)| *id == page);
        strokes
            .map(|(_, stroke, end)| {
                let rest = 1.0 - end.elapsed().as_secs_f32() / VISIBLE;
                (stroke.clone(), rest.clamp(0.0, 1.0))
            })
            .collect()
    }

    pub fn is_vanishing(&self) -> bool {
        !self.vanishing.is_empty()
    }

    fn erase(&mut self, page: usize, from: Point, to: Point) {
        let radius = self.options.eraser_radius;
        let whole = self.options.eraser == EraserMode::Delete;
        let layer = self.editor.layer(page);
        self.editor.edit_page(page, "Erase", |page| {
            let Some(layer) = page.layers.get_mut(layer).filter(|layer| layer.visible) else {
                return;
            };
            layer.elements = std::mem::take(&mut layer.elements)
                .into_iter()
                .flat_map(|element| match &*element {
                    Element::Stroke(stroke) => match cut(stroke, [from, to], radius) {
                        None => vec![element],
                        Some(_) if whole => vec![],
                        Some(pieces) => {
                            let pieces = pieces.into_iter().map(Element::Stroke);
                            pieces.map(Arc::new).collect()
                        }
                    },
                    Element::Geometry(geometry) => {
                        match erase_edges(geometry, [from, to], radius) {
                            None => vec![element],
                            Some(_) if whole => vec![],
                            Some(rest) if rest.object.edges().is_empty() => vec![],
                            Some(rest) => vec![Arc::new(Element::Geometry(rest))],
                        }
                    }
                    _ => vec![element],
                })
                .collect();
        });
    }

    // Shapes

    /// Takes the previous point into account, for straight lines and regular shapes.
    fn path_point(&mut self, pointer: &Pointer) -> Point {
        let point = self.snapped(pointer, &Self::anything);
        let Gesture::Path { points, .. } = &self.gesture else {
            return point;
        };
        let Some(last) = points.last().copied() else {
            return point;
        };
        let attracted = self
            .snap
            .is_some_and(|(_, target)| target.object.is_some() || self.options.snap_grid);
        match self.tool {
            Tool::Rectangle | Tool::Ellipse if pointer.shift => {
                let (dx, dy) = (point[0] - last[0], point[1] - last[1]);
                let side = dx.abs().max(dy.abs());
                [last[0] + side.copysign(dx), last[1] + side.copysign(dy)]
            }
            Tool::Rectangle | Tool::Ellipse | Tool::Axes | Tool::Spline => point,
            _ if pointer.shift => straighten(last, point, 15.0, 90.0),
            _ if self.options.snap_angle && !attracted && !pointer.alt => {
                straighten(last, point, 45.0, 2.0)
            }
            _ => point,
        }
    }

    fn add_point(&mut self, pointer: Pointer, press: bool) {
        let point = self.path_point(&pointer);
        if let Gesture::Path { next, pressed, .. } = &mut self.gesture {
            (*next, *pressed) = (point, press);
        }
        self.push_point(point);
    }

    fn push_point(&mut self, point: Point) {
        let grab = self.grab;
        let needed = self.tool.points().unwrap_or(0);
        let Gesture::Path { points, .. } = &mut self.gesture else {
            return;
        };
        let closes = needed == usize::MAX && points.len() > 2 && distance(points[0], point) <= grab;
        if closes {
            let first = points[0];
            points.push(first);
            return self.finish_path();
        }
        // The first click of a double click has added it already.
        if points
            .last()
            .is_some_and(|last| distance(*last, point) < 1e-3)
        {
            return;
        }
        points.push(point);
        if points.len() >= needed {
            self.finish_path();
        }
    }

    /// Ends a shape that has any number of points.
    pub fn finish_path(&mut self) {
        let gesture = std::mem::replace(&mut self.gesture, Gesture::None);
        self.snap = None;
        let Gesture::Path { page, points, .. } = gesture else {
            return;
        };
        match self.shape(&points) {
            Some(Element::Geometry(geometry)) => self.add_geometry(page, geometry),
            Some(element) => self.editor.add(page, "Draw shape", vec![Arc::new(element)]),
            None => {}
        }
    }

    /// The element that the current tool makes of some points.
    fn shape(&self, points: &[Point]) -> Option<Element> {
        let style = &self.options.pen;
        let stroke = |points: Vec<Point>, fill| {
            Some(Element::Stroke(Stroke {
                color: style.color,
                width: style.width,
                points,
                fill,
                dashes: style.dashes.clone(),
                audio: self.audio(),
                ..Stroke::default()
            }))
        };
        let geometry = |object| {
            Some(Element::Geometry(Geometry {
                object,
                color: style.color,
                width: style.width,
            }))
        };
        let (first, last) = (*points.first()?, *points.last()?);
        if points.len() < 2 {
            return None;
        }
        let (a, b) = (vec2(first), vec2(last));
        let id = self.editor.new_object_id();
        let fill = style.fill.map_or(-1, i32::from);
        match self.tool {
            Tool::Line => stroke(vec![first, last], None),
            Tool::Ellipse => stroke(shape::ellipse(first, last), style.fill),
            Tool::Arrow => stroke(shape::arrow(first, last, style.width, false), None),
            Tool::DoubleArrow => stroke(shape::arrow(first, last, style.width, true), None),
            Tool::Axes => stroke(shape::axes(first, last), None),
            Tool::Spline => stroke(shape::spline(points), None),
            Tool::Rectangle => geometry(rectangle(id, a, b, fill)),
            Tool::Edge => geometry(segment(id, a, b, EdgeKind::Line)),
            Tool::ConstructionLine => geometry(segment(id, a, b, EdgeKind::ConstructionLine)),
            Tool::Circle => geometry(circle(id, a, b, EdgeKind::Arc)),
            Tool::ConstructionCircle => geometry(circle(id, a, b, EdgeKind::ConstructionCircle)),
            Tool::Arc if points.len() == 2 => {
                geometry(segment(id, a, b, EdgeKind::ConstructionLine))
            }
            Tool::Arc => geometry(arc(id, a, vec2(points[1]), b)),
            Tool::Polyline => {
                let points: Vec<_> = points.iter().map(|p| vec2(*p)).collect();
                geometry(polyline(id, &points, fill)?)
            }
            _ => None,
        }
    }

    /// Objects of the same style that share a point with the new one become a single object.
    pub(crate) fn add_geometry(&mut self, page: usize, geometry: Geometry) {
        let layer = self.editor.layer(page);
        self.editor.edit_page(page, "Draw geometry", |page| {
            if page.layers.is_empty() {
                page.layers.push(vertex_xopp::Layer::default());
            }
            let layer = &mut page.layers[layer];
            layer.visible = true;
            let index = join(&mut layer.elements, geometry, usize::MAX);
            debug_assert!(index < layer.elements.len());
        });
    }

    // Selections

    pub fn chosen(&self) -> Option<&Chosen> {
        self.chosen.as_ref()
    }

    pub fn choose(&mut self, selection: Option<Selection>) {
        self.chosen = selection.and_then(|selection| {
            let texts = self.texts.get_or_insert_with(TextRenderer::new);
            let frames = selection.elements.iter().map(|e| frame(e, texts));
            let frame = union(frames)?;
            let freedom = Freedom::of(selection.elements.iter().map(|e| &**e));
            Some(Chosen {
                selection,
                frame,
                freedom,
                transform: Transform::default(),
            })
        });
    }

    /// Where the rotation handle is.
    fn rotation_handle(&self, frame: &Rect) -> Point {
        [
            f64::midpoint(frame.left, frame.right),
            frame.top - 4.0 * self.grab,
        ]
    }

    fn handles(&self, chosen: &Chosen) -> Vec<(Handle, Point)> {
        let Rect {
            left,
            top,
            right,
            bottom,
        } = chosen.frame;
        let mut handles = vec![];
        for x in -1i8..=1 {
            for y in -1i8..=1 {
                let corner = x != 0 && y != 0;
                if (x, y) != (0, 0) && (corner || chosen.freedom.stretch) {
                    let along = |low: f64, high: f64, t: i8| {
                        f64::midpoint(low, high) + (high - low) / 2.0 * f64::from(t)
                    };
                    let at = [along(left, right, x), along(top, bottom, y)];
                    handles.push((Handle::Border(x, y), at));
                }
            }
        }
        if chosen.freedom.rotate {
            handles.push((Handle::Rotate, self.rotation_handle(&chosen.frame)));
        }
        handles
    }

    /// What of the selection would be grabbed.
    pub fn handle_at(&self, page: usize, at: Point) -> Option<Handle> {
        let chosen = self.chosen.as_ref()?;
        if self.editor.index_of(chosen.selection.page) != Some(page) {
            return None;
        }
        let handles = self.handles(chosen);
        let near = handles
            .iter()
            .filter(|(_, p)| distance(*p, at) <= 1.5 * self.grab);
        let nearest = near.min_by(|a, b| distance(a.1, at).total_cmp(&distance(b.1, at)));
        if let Some((handle, _)) = nearest {
            return Some(*handle);
        }
        let Rect {
            left,
            top,
            right,
            bottom,
        } = chosen.frame;
        let g = self.grab;
        ((left - g..=right + g).contains(&at[0]) && (top - g..=bottom + g).contains(&at[1]))
            .then_some(Handle::Inside)
    }

    fn press_selecting(&mut self, pointer: &Pointer) {
        let handle = self.handle_at(pointer.page, pointer.at);
        if let Some(handle) = handle.filter(|_| !pointer.shift) {
            self.gesture = Gesture::Transform {
                page: pointer.page,
                handle,
                start: pointer.at,
                vertical: false,
            };
            return;
        }
        if !pointer.shift {
            self.chosen = None;
        }
        self.gesture = Gesture::Select {
            page: pointer.page,
            points: vec![pointer.at],
            add: pointer.shift,
        };
    }

    fn finish_selecting(&mut self, page: usize, mut points: Vec<Point>, add: bool) {
        let first = points[0];
        let click = points
            .iter()
            .all(|p| distance(first, *p) <= self.grab / 2.0);
        let layers = self.layers();
        let radius = self.grab / 2.0;
        let texts = self.texts.get_or_insert_with(TextRenderer::new);
        let found = if click || self.tool == Tool::SelectObject {
            self.editor.select_at(page, first, radius, layers, texts)
        } else {
            if points.len() == 2 {
                let [[x1, y1], [x2, y2]] = [points[0], points[1]];
                points = vec![[x1, y1], [x2, y1], [x2, y2], [x1, y2]];
            }
            self.editor.select_within(page, &points, layers, texts)
        };
        let previous = self.chosen.take().filter(|_| add);
        let Some(previous) = previous.map(|chosen| chosen.selection) else {
            return self.choose(found);
        };
        let Some(found) = found.filter(|found| found.page == previous.page) else {
            return self.choose(Some(previous));
        };
        // Selecting something twice removes it.
        let mut elements = previous.elements;
        for element in found.elements {
            match elements.iter().position(|e| Arc::ptr_eq(e, &element)) {
                Some(index) if click => drop(elements.remove(index)),
                Some(_) => {}
                None => elements.push(element),
            }
        }
        self.choose(Some(Selection {
            page: found.page,
            elements,
        }));
    }

    fn start_making_space(&mut self, pointer: &Pointer) {
        let layers = self.layers();
        let texts = self.texts.get_or_insert_with(TextRenderer::new);
        let mut below = self.editor.select_all(pointer.page, layers);
        if let Some(below) = &mut below {
            below
                .elements
                .retain(|element| frame(element, texts).top >= pointer.at[1]);
        }
        self.choose(below.filter(|below| !below.elements.is_empty()));
        if self.chosen.is_some() {
            self.gesture = Gesture::Transform {
                page: pointer.page,
                handle: Handle::Inside,
                start: pointer.at,
                vertical: true,
            };
        }
    }

    fn drag_selection(&mut self, pointer: &Pointer) {
        let (
            Gesture::Transform {
                handle,
                start,
                vertical,
                ..
            },
            Some(chosen),
        ) = (&self.gesture, &mut self.chosen)
        else {
            return;
        };
        let (at, start) = (pointer.at, *start);
        let frame = &chosen.frame;
        let center = [
            f64::midpoint(frame.left, frame.right),
            f64::midpoint(frame.top, frame.bottom),
        ];
        chosen.transform = match *handle {
            Handle::Inside => {
                let mut offset = [at[0] - start[0], at[1] - start[1]];
                if *vertical {
                    offset[0] = 0.0;
                } else if pointer.shift {
                    offset[usize::from(offset[0].abs() >= offset[1].abs())] = 0.0;
                }
                if self.options.snap_grid && !pointer.alt {
                    let grid = self.options.grid;
                    let corner = [frame.left, frame.top];
                    for axis in 0..2 {
                        if offset[axis] != 0.0 {
                            let target = corner[axis] + offset[axis];
                            offset[axis] = (target / grid).round() * grid - corner[axis];
                        }
                    }
                }
                Transform::moved(offset)
            }
            Handle::Rotate => {
                let angle = |p: Point| (p[1] - center[1]).atan2(p[0] - center[0]);
                let mut turn = angle(at) - angle(start);
                if pointer.shift || self.options.snap_angle && !pointer.alt {
                    let step = 15f64.to_radians();
                    let target = (turn / step).round() * step;
                    if pointer.shift || (turn - target).abs() < 1.5f64.to_radians() {
                        turn = target;
                    }
                }
                Transform::rotated(center, turn)
            }
            Handle::Border(x, y) => {
                let anchor = |low: f64, high: f64, t: i8| if t < 0 { high } else { low };
                let anchor = [
                    anchor(frame.left, frame.right, x),
                    anchor(frame.top, frame.bottom, y),
                ];
                let size = [frame.right - frame.left, frame.bottom - frame.top];
                let grown = |axis: usize, t: i8| {
                    if t == 0 || size[axis] < 1e-6 {
                        return 1.0;
                    }
                    let change = (at[axis] - start[axis]) * f64::from(t);
                    // Neither mirrored nor too small to be grabbed again.
                    ((size[axis] + change) / size[axis]).max(1.0 / size[axis].max(1.0))
                };
                let (mut sx, mut sy) = (grown(0, x), grown(1, y));
                if x != 0 && y != 0 && (!chosen.freedom.stretch || !pointer.shift) {
                    let factor = if size[0] * sx.max(1.0 / sx) > size[1] * sy.max(1.0 / sy) {
                        sx
                    } else {
                        sy
                    };
                    (sx, sy) = (factor, factor);
                }
                Transform::scaled(anchor, sx, sy)
            }
        };
    }

    fn finish_transform(&mut self, page: usize, start: Point, over: Option<Pointer>) {
        let Some(mut chosen) = self.chosen.take() else {
            return;
        };
        let transform = std::mem::take(&mut chosen.transform);
        if transform == Transform::default() {
            if self.tool != Tool::VerticalSpace {
                self.chosen = Some(chosen);
            }
            return;
        }
        let other = over.filter(|over| over.page != page && self.tool.selects());
        let moved = match other {
            Some(over) => {
                let offset = [over.at[0] - start[0], over.at[1] - start[1]];
                self.editor
                    .transfer(&chosen.selection, over.page, Transform::moved(offset))
            }
            None => Some(self.editor.transform(&chosen.selection, transform)),
        };
        if self.tool.selects() {
            self.choose(moved);
        }
    }

    /// Applies a change to the selected elements, which stay selected.
    pub fn change_chosen(
        &mut self,
        name: &'static str,
        change: impl Fn(&Element) -> Option<Element>,
    ) {
        if let Some(chosen) = self.chosen.take() {
            let changed = self.editor.change(name, &chosen.selection, change);
            self.choose(Some(changed));
        }
    }

    pub fn move_chosen(&mut self, offset: Point) {
        self.change_chosen("Move", |element| {
            Some(transformed(element, Transform::moved(offset)))
        });
    }

    pub fn delete_chosen(&mut self) -> bool {
        self.cancel();
        if let Some(chosen) = self.chosen.take() {
            self.editor.delete(&chosen.selection);
            return true;
        }
        false
    }

    /// Adds elements in the middle of what is visible, and selects them.
    pub fn paste(&mut self, page: usize, center: Option<Point>, mut elements: Vec<Element>) {
        self.cancel();
        let texts = self.texts.get_or_insert_with(TextRenderer::new);
        let bounds = union(elements.iter().map(|e| frame(e, texts)));
        if let (Some([x, y]), Some(bounds)) = (center, bounds) {
            let offset = [
                x - f64::midpoint(bounds.left, bounds.right),
                y - f64::midpoint(bounds.top, bounds.bottom),
            ];
            for element in &mut elements {
                *element = transformed(element, Transform::moved(offset));
            }
        }
        let pasted = self.editor.paste(page, "Paste", elements);
        if !self.tool.selects() {
            self.set_tool(Tool::SelectRectangle);
        }
        self.choose(pasted);
    }

    // Text

    /// The text at a point, or a new one.
    pub fn start_typing(&mut self, page: usize, at: Point) -> Option<&Typing> {
        self.cancel();
        let id = *self.editor.ids().get(page)?;
        let texts = self.texts.get_or_insert_with(TextRenderer::new);
        let found = self.editor.find(page, |element| {
            matches!(element, Element::Text(_)) && self.editor.is_at(element, at, self.grab, texts)
        });
        let original = found.and_then(|at| self.editor.element(at)).cloned();
        let text = match original.as_deref() {
            Some(Element::Text(text)) => text.clone(),
            _ => Text {
                text: String::new(),
                font: self.options.font.clone(),
                size: self.options.font_size,
                x: at[0],
                // The pointer is at the middle of the first line.
                y: at[1] - self.options.font_size * 0.6,
                color: self.options.text_color,
                audio: self.audio(),
            },
        };
        self.typing = Some(Typing {
            page: id,
            text,
            original,
        });
        self.typing.as_ref()
    }

    pub fn typing(&self) -> Option<&Typing> {
        self.typing.as_ref()
    }

    pub fn typing_mut(&mut self) -> Option<&mut Text> {
        self.typing.as_mut().map(|typing| &mut typing.text)
    }

    /// Empty texts are removed.
    pub fn finish_typing(&mut self) {
        let Some(Typing {
            page,
            text,
            original,
        }) = self.typing.take()
        else {
            return;
        };
        let empty = text.text.trim().is_empty();
        let element = Element::Text(text);
        match original {
            Some(original) if *original == element => {}
            Some(original) => {
                let selection = Selection {
                    page,
                    elements: vec![original],
                };
                if empty {
                    self.editor.delete(&selection);
                } else {
                    self.editor
                        .change("Edit text", &selection, |_| Some(element.clone()));
                }
            }
            None if empty => {}
            None => {
                if let Some(page) = self.editor.index_of(page) {
                    self.editor.add(page, "Write text", vec![Arc::new(element)]);
                }
            }
        }
    }

    // History

    pub fn undo(&mut self) -> Option<PageId> {
        self.finish_typing();
        self.cancel();
        let page = self.editor.undo();
        self.forget_missing();
        page
    }

    pub fn redo(&mut self) -> Option<PageId> {
        self.finish_typing();
        self.cancel();
        let page = self.editor.redo();
        self.forget_missing();
        page
    }

    /// Has to be called after the document was changed without the methods of the session.
    pub fn forget_missing(&mut self) {
        if let Some(chosen) = &self.chosen
            && !self.editor.is_valid(&chosen.selection)
        {
            self.chosen = None;
        }
        if let Some(mut parts) = self.parts.take()
            && let Some((_, geometry)) = self.geometry(parts.page, parts.object)
        {
            parts.parts.retain(|part| geometry.object.contains(*part));
            self.parts = Some(parts);
        }
    }

    // Parts of geometry

    pub fn parts(&self) -> Option<&Parts> {
        self.parts.as_ref()
    }

    pub fn set_parts(&mut self, parts: Option<Parts>) {
        self.parts = parts;
    }

    pub(crate) fn geometry(&self, page: PageId, id: ObjectId) -> Option<(Position, &Geometry)> {
        let page = self.editor.index_of(page)?;
        let at = self.editor.find(
            page,
            |element| matches!(element, Element::Geometry(geometry) if geometry.object.id == id),
        )?;
        match &**self.editor.element(at)? {
            Element::Geometry(geometry) => Some((at, geometry)),
            _ => None,
        }
    }

    fn press_geometry(&mut self, pointer: &Pointer) {
        let (at, radius) = (vec2(pointer.at), self.grab);
        let extend = pointer.shift || pointer.control;
        // The object that is edited already comes first, so that its parts stay within reach.
        let current = self
            .parts
            .as_ref()
            .filter(|parts| self.editor.index_of(parts.page) == Some(pointer.page));
        let hit = current.and_then(|parts| {
            let (_, geometry) = self.geometry(parts.page, parts.object)?;
            Some((parts.object, geometry.object.part_at(at, radius)?))
        });
        let hit = hit
            .filter(|(_, part)| !matches!(part, Part::Face(_)))
            .or_else(|| {
                let found = self.editor.find(pointer.page, |element| match element {
                    Element::Geometry(geometry) => geometry.object.part_at(at, radius).is_some(),
                    _ => false,
                })?;
                match &**self.editor.element(found)? {
                    Element::Geometry(geometry) => {
                        Some((geometry.object.id, geometry.object.part_at(at, radius)?))
                    }
                    _ => None,
                }
            });
        let page = self.editor.ids()[pointer.page];
        let Some((object, part)) = hit else {
            if !extend {
                self.parts = None;
            }
            return;
        };
        if let (Part::Edge(edge), true) = (part, pointer.clicks == 2) {
            return self.insert_vertex(page, object, edge, at);
        }
        let mut parts = self
            .parts
            .take()
            .filter(|parts| parts.page == page && parts.object == object)
            .unwrap_or(Parts {
                page,
                object,
                parts: vec![],
            });
        match parts.parts.iter().position(|p| *p == part) {
            Some(index) if extend => drop(parts.parts.remove(index)),
            Some(_) => {}
            None if extend => parts.parts.push(part),
            None => parts.parts = vec![part],
        }
        self.parts = Some(parts);
        let Some((_, geometry)) = self.geometry(page, object) else {
            return;
        };
        self.gesture = Gesture::Geometry {
            page: pointer.page,
            start: pointer.at,
            preview: Box::new(geometry.clone()),
            target: None,
            moved: false,
        };
    }

    fn insert_vertex(
        &mut self,
        page: PageId,
        object: ObjectId,
        edge: vertex_geometry::EdgeId,
        at: Vec2,
    ) {
        let mut inserted = None;
        self.edit_geometry(page, object, "Insert vertex", |object| {
            let position = |id| object.position(id);
            let Some((a, b)) = object
                .edge(edge)
                .and_then(|e| Some((position(e.start)?, position(e.end)?)))
            else {
                return;
            };
            let along = b - a;
            let t = (at - a).dot(along) / along.dot(along).max(1e-9);
            inserted = object.split_edge(edge, a + along * t.clamp(0.0, 1.0));
        });
        if let Some(vertex) = inserted {
            self.parts = Some(Parts {
                page,
                object,
                parts: vec![Part::Vertex(vertex)],
            });
        }
    }

    /// Changes an object, unless that would leave nothing of it or change nothing.
    pub(crate) fn edit_geometry(
        &mut self,
        page: PageId,
        id: ObjectId,
        name: &'static str,
        edit: impl FnOnce(&mut GeometryObject),
    ) {
        let Some((at, geometry)) = self.geometry(page, id) else {
            return;
        };
        let mut changed = geometry.clone();
        edit(&mut changed.object);
        if changed == *geometry {
            return;
        }
        let elements = if changed.object.vertices().is_empty() {
            vec![]
        } else {
            vec![Arc::new(Element::Geometry(changed))]
        };
        self.editor.replace(name, at, elements);
        self.forget_missing();
    }

    fn drag_geometry(&mut self, pointer: &Pointer) {
        let Some(parts) = self.parts.clone() else {
            return;
        };
        let Some((_, geometry)) = self.geometry(parts.page, parts.object) else {
            return;
        };
        let original = geometry.clone();
        let mut held: Vec<_> = parts
            .parts
            .iter()
            .flat_map(|part| original.object.vertices_of(*part))
            .collect();
        held.sort_unstable();
        held.dedup();
        let (start, was_moved) = match &self.gesture {
            Gesture::Geometry { start, moved, .. } => (*start, *moved),
            _ => return,
        };
        if !was_moved && distance(start, pointer.at) < self.grab / 2.0 || held.is_empty() {
            return;
        }
        // Edges that move along would always be the closest ones.
        let moves = |target: &SnapTarget| {
            let ends = |edge| {
                let edge = original.object.edge(edge);
                edge.is_some_and(|e| held.contains(&e.start) || held.contains(&e.end))
            };
            target.object == Some(parts.object)
                && (target.vertex.is_some_and(|v| held.contains(&v))
                    || target.edge.is_some_and(ends))
        };
        let single = match held[..] {
            [vertex] => original.object.position(vertex),
            _ => None,
        };
        let mut offset = vec2(pointer.at) - vec2(start);
        let mut target = None;
        if let Some(position) = single {
            let wanted = position + offset;
            let at = Pointer {
                at: [wanted.x, wanted.y],
                ..*pointer
            };
            offset = vec2(self.snapped(&at, &moves)) - position;
            target = self.snap.map(|(_, target)| target);
        } else if pointer.shift {
            if offset.x.abs() >= offset.y.abs() {
                offset.y = 0.0;
            } else {
                offset.x = 0.0;
            }
        }
        let mut changed = original;
        for id in &held {
            if let Some(position) = changed.object.position(*id) {
                changed.object.set_position(*id, position + offset);
            }
        }
        // Otherwise, it remains where the constraints permitted it to be.
        if !vertex_geometry::solve_pinned(&mut changed.object, &held, 64) {
            return;
        }
        if let Gesture::Geometry {
            preview,
            target: snapped,
            moved,
            ..
        } = &mut self.gesture
        {
            (**preview, *snapped, *moved) = (changed, target, true);
        }
    }

    fn finish_geometry(&mut self, page: usize, geometry: Geometry, target: Option<SnapTarget>) {
        let Some(parts) = self.parts.clone() else {
            return;
        };
        let Some((at, _)) = self.geometry(parts.page, parts.object) else {
            return;
        };
        // Dropping a vertex on something connects them.
        let connects = target.is_some_and(|target| target.vertex.is_some());
        self.editor.edit_page(page, "Edit geometry", |page| {
            let elements = &mut page.layers[at.layer].elements;
            let mut geometry = geometry;
            if let (Some(target), [Part::Vertex(vertex)]) = (target, &parts.parts[..])
                && target.object == Some(parts.object)
            {
                match (target.vertex, target.edge) {
                    (Some(other), _) => drop(geometry.object.merge_vertex(*vertex, other)),
                    (None, Some(edge)) => drop(geometry.object.split_edge_at(edge, *vertex)),
                    _ => {}
                }
            }
            if connects {
                elements.remove(at.index);
                join(elements, geometry, at.index);
            } else {
                elements[at.index] = Arc::new(Element::Geometry(geometry));
            }
        });
        self.forget_missing();
    }

    // Display

    /// Elements that are shown in another way at the moment.
    pub fn hidden(&self) -> Option<(PageId, Vec<Arc<Element>>)> {
        if let Some(Typing {
            page,
            original: Some(original),
            ..
        }) = &self.typing
        {
            return Some((*page, vec![original.clone()]));
        }
        match &self.gesture {
            Gesture::Transform { .. } => {
                let chosen = self.chosen.as_ref()?;
                (chosen.transform != Transform::default())
                    .then(|| (chosen.selection.page, chosen.selection.elements.clone()))
            }
            Gesture::Geometry { moved: true, .. } => {
                let parts = self.parts.as_ref()?;
                let (at, _) = self.geometry(parts.page, parts.object)?;
                Some((parts.page, vec![self.editor.element(at)?.clone()]))
            }
            _ => None,
        }
    }

    /// Selected elements that are being moved.
    pub fn floating(&self) -> Option<&Chosen> {
        let chosen = self.chosen.as_ref()?;
        (chosen.transform != Transform::default()).then_some(chosen)
    }

    pub fn overlay(&self, page: usize) -> Overlay {
        let mut overlay = Overlay::default();
        let Some(id) = self.editor.ids().get(page).copied() else {
            return overlay;
        };
        if let Some((on, target)) = self.snap
            && on == page
        {
            overlay.snap = Some(target);
        }
        if let Some(chosen) = &self.chosen
            && chosen.selection.page == id
            && self.tool.selects()
        {
            let map = |p: Point| chosen.transform.apply(p);
            let mut outline = corners(&chosen.frame).map(map).to_vec();
            outline.push(outline[0]);
            overlay.outlines.push(outline);
            let handles = self.handles(chosen).into_iter();
            overlay.handles = handles.map(|(_, at)| map(at)).collect();
        }
        if let Some(parts) = &self.parts
            && parts.page == id
        {
            let preview = match &self.gesture {
                Gesture::Geometry {
                    preview,
                    moved: true,
                    ..
                } => {
                    overlay.strokes.extend(preview.fallback_strokes());
                    Some(&preview.object)
                }
                _ => self.geometry(id, parts.object).map(|(_, g)| &g.object),
            };
            if let Some(object) = preview {
                let point = |p: Vec2| [p.x, p.y];
                overlay
                    .vertices
                    .extend(object.vertices().iter().map(|v| point(v.position)));
                let lines = parts.parts.iter().filter_map(|part| match part {
                    Part::Vertex(id) => Some(vec![point(object.position(*id)?)]),
                    Part::Edge(id) => {
                        let line = object.flatten_edge(object.edge(*id)?);
                        Some(line.into_iter().map(point).collect())
                    }
                    Part::Face(id) => {
                        let ids = object.face(*id)?.vertices.iter();
                        let mut line: Vec<_> = ids
                            .filter_map(|id| object.position(*id))
                            .map(point)
                            .collect();
                        line.push(*line.first()?);
                        Some(line)
                    }
                });
                overlay.highlighted.extend(lines);
            }
        }
        match &self.gesture {
            Gesture::Write(draft) if draft.page == page => {
                overlay.strokes.push(draft.stroke.clone());
            }
            Gesture::Select {
                page: on, points, ..
            } if *on == page && points.len() > 1 => {
                let mut outline = points.clone();
                if self.tool != Tool::SelectLasso {
                    let [[x1, y1], [x2, y2]] = [points[0], points[1]];
                    outline = vec![[x1, y1], [x2, y1], [x2, y2], [x1, y2], [x1, y1]];
                }
                overlay.outlines.push(outline);
            }
            Gesture::Path {
                page: on,
                points,
                next,
                ..
            } if *on == page => {
                let mut points = points.clone();
                if points
                    .last()
                    .is_some_and(|last| distance(*last, *next) > 1e-3)
                {
                    points.push(*next);
                }
                match self.shape(&points) {
                    Some(Element::Stroke(stroke)) => overlay.strokes.push(stroke),
                    Some(Element::Geometry(geometry)) => {
                        overlay.strokes.extend(geometry.fallback_strokes());
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        overlay
    }
}

/// What is left of an object after an eraser went over it. `None` if it was not touched.
fn erase_edges(geometry: &Geometry, eraser: [Point; 2], radius: f64) -> Option<Geometry> {
    let object = &geometry.object;
    let touched: Vec<_> = object
        .edges()
        .iter()
        .filter(|edge| {
            let points = object.flatten_edge(edge);
            let stroke = Stroke {
                width: geometry.width,
                points: points.iter().map(|p| [p.x, p.y]).collect(),
                ..Stroke::default()
            };
            stroke.points.len() > 1 && cut(&stroke, eraser, radius).is_some()
        })
        .map(|edge| edge.id)
        .collect();
    if touched.is_empty() {
        return None;
    }
    let mut rest = geometry.clone();
    for edge in touched {
        rest.object.remove_edge(edge);
    }
    Some(rest)
}

/// Adds an object, together with all those of the same style that it touches. Returns where it is.
fn join(elements: &mut Vec<Arc<Element>>, mut geometry: Geometry, at: usize) -> usize {
    let mut at = at;
    let mut base: Option<Geometry> = None;
    if !geometry.object.is_spatial() {
        while let Some(index) = elements.iter().position(|element| match &**element {
            Element::Geometry(other) => {
                other.color == geometry.color
                    && other.width == geometry.width
                    && !other.object.is_spatial()
                    && other.object.meets(&geometry.object)
            }
            _ => false,
        }) {
            let Element::Geometry(other) = Arc::unwrap_or_clone(elements.remove(index)) else {
                continue;
            };
            // The oldest one keeps its identity, and what refers to it.
            match &mut base {
                None => {
                    let mut merged = other;
                    merged.object.absorb(&geometry.object);
                    at = index;
                    geometry = merged.clone();
                    base = Some(merged);
                }
                Some(merged) => {
                    merged.object.absorb(&other.object);
                    at -= usize::from(index < at);
                    geometry = merged.clone();
                }
            }
        }
    }
    let at = at.min(elements.len());
    elements.insert(at, Arc::new(Element::Geometry(geometry)));
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Side;
    use vertex_geometry::ConstraintKind;

    fn session(tool: Tool) -> Session {
        Session::new(Editor::new(), Options::default(), tool)
    }

    fn at(x: f64, y: f64) -> Pointer {
        Pointer {
            at: [x, y],
            clicks: 1,
            ..Pointer::default()
        }
    }

    fn draw(session: &mut Session, points: &[Point]) {
        session.press(at(points[0][0], points[0][1]));
        for [x, y] in &points[1..] {
            session.drag(at(*x, *y));
        }
        let [x, y] = points[points.len() - 1];
        session.release(Some(at(x, y)));
    }

    fn click(session: &mut Session, x: f64, y: f64) {
        draw(session, &[[x, y]]);
    }

    fn elements(session: &Session) -> Vec<Arc<Element>> {
        let layers = session.editor.pages()[0].layers.iter();
        layers.flat_map(|layer| layer.elements.clone()).collect()
    }

    fn object(session: &Session, index: usize) -> GeometryObject {
        match &*elements(session)[index] {
            Element::Geometry(geometry) => geometry.object.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn points(session: &Session, index: usize) -> Vec<Point> {
        match &*elements(session)[index] {
            Element::Stroke(stroke) => stroke.points.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn erasing_is_a_single_step() {
        let mut session = session(Tool::Pen);
        for y in [10.0, 20.0] {
            draw(&mut session, &[[0.0, y], [100.0, y]]);
        }
        let before = elements(&session);
        session.set_tool(Tool::Eraser);
        draw(&mut session, &[[50.0, 0.0], [50.0, 15.0], [50.0, 30.0]]);
        assert_eq!(elements(&session).len(), 4);
        assert_eq!(session.editor.undo_name(), Some("Erase"));
        session.undo();
        assert_eq!(elements(&session), before);

        session.options.eraser = EraserMode::Delete;
        draw(&mut session, &[[50.0, 15.0], [50.0, 30.0]]);
        assert_eq!(elements(&session), before[..1]);
        session.options.eraser = EraserMode::Whiteout;
        draw(&mut session, &[[50.0, 15.0], [50.0, 30.0]]);
        assert!(matches!(&*elements(&session)[1], Element::Stroke(s) if s.tool == InkTool::Eraser));
        // The other end of the pen erases with any tool.
        session.options.eraser = EraserMode::Delete;
        session.set_tool(Tool::Pen);
        session.press(Pointer {
            eraser: true,
            ..at(5.0, 10.0)
        });
        session.release(None);
        assert_eq!(elements(&session).len(), 1);
    }

    #[test]
    fn selections_are_moved_scaled_and_rotated() {
        let mut session = session(Tool::Pen);
        draw(&mut session, &[[100.0, 100.0], [200.0, 200.0]]);
        draw(&mut session, &[[300.0, 300.0], [310.0, 300.0]]);
        session.set_tool(Tool::SelectRectangle);
        draw(&mut session, &[[90.0, 90.0], [210.0, 210.0]]);
        assert_eq!(session.chosen().unwrap().selection.elements.len(), 1);

        session.press(at(150.0, 150.0));
        session.drag(at(160.0, 170.0));
        assert_eq!(points(&session, 0)[0], [100.0, 100.0]);
        assert_eq!(session.hidden().unwrap().1.len(), 1);
        assert!(session.floating().is_some());
        session.release(Some(at(160.0, 170.0)));
        assert_eq!(points(&session, 0), [[110.0, 120.0], [210.0, 220.0]]);
        assert!(session.hidden().is_none());

        // The lower right corner, away from the upper left one.
        let frame = session.chosen().unwrap().frame;
        let size = frame.right - frame.left;
        draw(
            &mut session,
            &[
                [frame.right, frame.bottom],
                [frame.right + size, frame.bottom + size],
            ],
        );
        let scaled = points(&session, 0);
        assert!((scaled[1][0] - scaled[0][0] - 200.0).abs() < 1e-6);
        assert_eq!(session.editor.undo_name(), Some("Transform"));

        let frame = session.chosen().unwrap().frame;
        let handle = session.rotation_handle(&frame);
        let center = f64::midpoint(frame.top, frame.bottom);
        draw(&mut session, &[handle, [frame.right + 50.0, center]]);
        let rotated = points(&session, 0);
        assert!((rotated[0][0] - scaled[1][0]).abs() < 1e-6, "{rotated:?}");

        session.undo();
        session.undo();
        session.undo();
        assert_eq!(points(&session, 0), [[100.0, 100.0], [200.0, 200.0]]);
        session.escape();
        click(&mut session, 305.0, 300.0);
        assert!(session.delete_chosen() && elements(&session).len() == 1);
    }

    #[test]
    fn selections_can_grow_and_change_pages() {
        let mut session = session(Tool::Pen);
        session
            .editor
            .insert_pages(1, vec![vertex_xopp::Page::default()]);
        for y in [100.0, 200.0] {
            draw(&mut session, &[[100.0, y], [200.0, y]]);
        }
        session.set_tool(Tool::SelectObject);
        click(&mut session, 150.0, 100.0);
        let shift = Pointer {
            shift: true,
            ..at(150.0, 200.0)
        };
        session.press(shift);
        session.release(Some(shift));
        assert_eq!(session.chosen().unwrap().selection.elements.len(), 2);
        session.press(shift);
        session.release(Some(shift));
        assert_eq!(session.chosen().unwrap().selection.elements.len(), 1);

        session.press(at(150.0, 100.0));
        session.drag(at(150.0, 900.0));
        session.release(Some(Pointer {
            page: 1,
            ..at(150.0, 50.0)
        }));
        assert_eq!(elements(&session).len(), 1);
        let other = &session.editor.pages()[1].layers[0].elements;
        assert!(matches!(&*other[0], Element::Stroke(s) if s.points[0] == [100.0, 50.0]));
        assert!(session.chosen().is_some());
    }

    #[test]
    fn space_is_made_below_the_pointer() {
        let mut session = session(Tool::Pen);
        for y in [100.0, 200.0, 300.0] {
            draw(&mut session, &[[100.0, y], [200.0, y]]);
        }
        session.set_tool(Tool::VerticalSpace);
        draw(&mut session, &[[50.0, 150.0], [90.0, 190.0]]);
        let heights = [0, 1, 2].map(|i| points(&session, i)[0]);
        assert_eq!(heights, [[100.0, 100.0], [100.0, 240.0], [100.0, 340.0]]);
        assert!(session.chosen().is_none());
        click(&mut session, 50.0, 800.0);
        assert!(!session.is_busy());
    }

    #[test]
    fn shapes_are_drawn_by_dragging_or_clicking() {
        let mut session = session(Tool::Line);
        draw(&mut session, &[[100.0, 100.0], [200.0, 101.0]]);
        // Almost horizontal lines are meant to be so.
        assert_eq!(points(&session, 0)[1][1], 100.0);
        click(&mut session, 100.0, 300.0);
        assert!(session.is_busy());
        session.hover(at(150.0, 350.0));
        assert_eq!(session.overlay(0).strokes.len(), 1);
        click(&mut session, 200.0, 350.0);
        assert!(!session.is_busy());
        assert_eq!(points(&session, 1), [[100.0, 300.0], [200.0, 350.0]]);

        session.set_tool(Tool::Ellipse);
        session.press(at(300.0, 300.0));
        let shift = Pointer {
            shift: true,
            ..at(400.0, 320.0)
        };
        session.drag(shift);
        session.release(Some(shift));
        let lowest = points(&session, 2).into_iter().map(|p| p[1]);
        assert!((lowest.fold(0.0, f64::max) - 400.0).abs() < 1e-6);

        session.set_tool(Tool::Recognizer);
        let circle: Vec<_> = (0..=40)
            .map(|i| (f64::from(i) * std::f64::consts::TAU / 40.0).sin_cos())
            .map(|(sin, cos)| [300.0 + 60.0 * cos, 600.0 + 58.0 * sin])
            .collect();
        draw(&mut session, &circle);
        assert!(session.take_written().is_none());
        let recognized = points(&session, 3);
        assert_eq!(recognized.first(), recognized.last());
        for [x, y] in recognized {
            assert!(((x - 300.0).hypot(y - 600.0) - 59.0).abs() < 1.0);
        }
    }

    #[test]
    fn handwriting_becomes_text_that_can_be_undone() {
        let mut session = session(Tool::Recognizer);
        let word = |text: &str, strokes: &[usize]| Word {
            text: text.to_owned(),
            strokes: strokes.to_vec(),
        };
        let write = |session: &mut Session, x: f64| {
            draw(session, &[[x, 100.0], [x + 6.0, 101.0], [x + 2.0, 114.4]]);
        };
        write(&mut session, 100.0);
        write(&mut session, 112.0);
        write(&mut session, 200.0);
        let written = session.take_written().unwrap();
        assert_eq!(written.elements.len(), 3);
        assert!(session.take_written().is_none());
        // The last stroke was not read, so it stays.
        let texts = session.replace_written(&written, &[word("77", &[0, 1])]);
        assert_eq!(texts.unwrap().elements.len(), 1);
        let elements = &session.editor.pages()[0].layers[0].elements;
        let kinds = elements.iter().map(|element| match &**element {
            Element::Text(text) => text.text.as_str(),
            _ => "stroke",
        });
        assert!(kinds.eq(["stroke", "77"]));
        // The strokes are gone, so they are not read again.
        assert!(
            session
                .replace_written(&written, &[word("77", &[0, 1])])
                .is_none()
        );
        session.undo();
        assert_eq!(
            session.editor.pages()[0].layers[0].elements,
            written.elements
        );

        write(&mut session, 300.0);
        session.undo();
        assert!(session.take_written().is_none());
    }

    #[test]
    fn only_wanted_things_are_recognized() {
        let line = [[100.0, 300.0], [150.0, 301.0], [200.0, 300.0]];
        for (wanted, is_shape) in [
            (Recognize::Everything, true),
            (Recognize::Shapes, true),
            (Recognize::Text, false),
        ] {
            let mut session = session(Tool::Recognizer);
            session.options.recognize = wanted;
            draw(&mut session, &line);
            assert_eq!(points(&session, 0).len() == 2, is_shape, "{wanted:?}");
            assert_eq!(session.take_written().is_none(), is_shape);
            draw(&mut session, &[[10.0, 10.0], [15.0, 11.0], [12.0, 20.0]]);
            let is_text = wanted != Recognize::Shapes;
            assert_eq!(session.take_written().is_some(), is_text, "{wanted:?}");
        }
    }

    #[test]
    fn geometry_grows_together() {
        let mut session = session(Tool::Polyline);
        for [x, y] in [[100.0, 100.0], [200.0, 100.0], [200.0, 200.0]] {
            click(&mut session, x, y);
        }
        // Close to the start.
        click(&mut session, 103.0, 102.0);
        assert!(!session.is_busy());
        session.set_tool(Tool::Edge);
        draw(&mut session, &[[202.0, 98.0], [300.0, 150.0]]);
        assert_eq!(elements(&session).len(), 1);
        let merged = object(&session, 0);
        assert_eq!((merged.vertices().len(), merged.edges().len()), (4, 4));

        // Another color makes another object.
        session.options.pen.color = Color::hex(0xff0000);
        draw(&mut session, &[[300.0, 150.0], [400.0, 250.0]]);
        assert_eq!(elements(&session).len(), 2);
        assert_eq!(
            object(&session, 1).vertices()[0].position,
            Vec2::new(300.0, 150.0)
        );

        session.set_tool(Tool::Polyline);
        click(&mut session, 100.0, 500.0);
        click(&mut session, 200.0, 550.0);
        session.press(Pointer {
            clicks: 2,
            ..at(200.0, 550.0)
        });
        session.release(None);
        assert!(!session.is_busy());
        assert_eq!(object(&session, 2).edges().len(), 1);
    }

    #[test]
    fn vertices_are_dragged_with_their_constraints() {
        let mut session = session(Tool::Rectangle);
        draw(&mut session, &[[100.0, 100.0], [200.0, 200.0]]);
        session.set_tool(Tool::EditGeometry);
        click(&mut session, 150.0, 100.0);
        assert_eq!(session.possible_constraints().len(), 4);
        assert!(session.constrain(ConstraintKind::Horizontal));
        draw(&mut session, &[[200.0, 100.0], [230.0, 60.0]]);
        let changed = object(&session, 0);
        let positions: Vec<_> = changed.vertices().iter().map(|v| v.position).collect();
        assert_eq!(positions[0], Vec2::new(100.0, 60.0));
        assert_eq!(positions[1], Vec2::new(230.0, 60.0));
        assert_eq!(positions[2], Vec2::new(200.0, 200.0));

        // Dropped on another vertex, both become one.
        draw(&mut session, &[[100.0, 200.0], [198.0, 203.0]]);
        assert_eq!(object(&session, 0).vertices().len(), 3);
        session.undo();
        assert_eq!(object(&session, 0).vertices().len(), 4);

        session.press(Pointer {
            clicks: 2,
            ..at(150.0, 200.0)
        });
        session.release(None);
        assert_eq!(object(&session, 0).vertices().len(), 5);
        assert!(session.delete_parts());
        assert_eq!(object(&session, 0).vertices().len(), 4);
    }

    #[test]
    fn values_of_constraints_can_be_changed() {
        let mut session = session(Tool::Edge);
        draw(&mut session, &[[100.0, 100.0], [200.0, 150.0]]);
        session.set_tool(Tool::EditGeometry);
        click(&mut session, 150.0, 125.0);
        assert!(session.constrain(ConstraintKind::FixedLength));
        assert!(session.constrain(ConstraintKind::Horizontal));
        let length = session.constraints()[0].clone();
        assert!((length.value - 12500f64.sqrt()).abs() < 1e-6);
        assert!(session.set_constraint(length.id, 50.0));
        let edge = object(&session, 0);
        let [a, b] = [0, 1].map(|i| edge.vertices()[i].position);
        assert!((a.distance(b) - 50.0).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6);
        assert!(!session.set_constraint(length.id, -1.0) || object(&session, 0) != edge);
    }

    #[test]
    fn faces_and_boxes() {
        let mut session = session(Tool::Rectangle);
        draw(&mut session, &[[100.0, 100.0], [200.0, 200.0]]);
        session.set_tool(Tool::EditGeometry);
        click(&mut session, 100.0, 100.0);
        session.select_all_parts();
        assert!(session.can_fill());
        session.fill(100);
        assert_eq!(object(&session, 0).faces().len(), 1);
        click(&mut session, 150.0, 150.0);
        session.extrude(80.0);
        let solid = object(&session, 0);
        assert_eq!((solid.faces().len(), solid.edges().len()), (6, 12));
        session.look_from(Side::Front);
        let bounds = object(&session, 0).bounds().unwrap();
        assert!((bounds.max.x - bounds.min.x - 100.0).abs() < 1e-6);

        session.add_box(0, [400.0, 400.0]);
        assert_eq!(elements(&session).len(), 2);
        assert!(session.object().unwrap().is_spatial());
        // Erasing one edge of it also removes the faces beside.
        session.options.eraser_radius = 1.0;
        let edge = object(&session, 1).edges()[0].clone();
        let middle = object(&session, 1).position(edge.start).unwrap();
        session.set_tool(Tool::Eraser);
        click(&mut session, middle.x, middle.y);
        assert!(object(&session, 1).edges().len() < 12);
    }

    #[test]
    fn texts_are_edited_in_place() {
        let mut session = session(Tool::Text);
        session.start_typing(0, [100.0, 100.0]);
        session.typing_mut().unwrap().text = "Hello".into();
        session.finish_typing();
        assert_eq!(elements(&session).len(), 1);
        // Slightly beside the text, like most clicks at its start.
        let typing = session.start_typing(0, [99.0, 100.0]).unwrap();
        assert_eq!(typing.text.text, "Hello");
        assert_eq!(session.hidden().unwrap().1.len(), 1);
        session.typing_mut().unwrap().text = String::new();
        session.finish_typing();
        assert!(elements(&session).is_empty());
        session.start_typing(0, [100.0, 100.0]);
        session.finish_typing();
        assert_eq!(session.editor.undo_name(), Some("Delete"));
    }

    #[test]
    fn the_laser_leaves_nothing() {
        let mut session = session(Tool::Laser);
        draw(&mut session, &[[100.0, 100.0], [200.0, 200.0]]);
        assert!(elements(&session).is_empty() && session.is_vanishing());
        let page = session.editor.ids()[0];
        assert_eq!(session.laser(page).len(), 1);
        assert!(!session.editor.is_modified());
    }
}
