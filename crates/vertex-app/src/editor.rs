// SPDX-License-Identifier: AGPL-3.0-or-later
//! The open document and its undo history. Knows nothing about the UI.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vertex_xopp::{Color, Document, Element, Page, Stroke, Tool};

/// Lightest possible touch, so that a stroke never disappears completely.
const MIN_PRESSURE: f64 = 0.05;
/// Points closer than this (in page units) add nothing but size.
const MIN_DISTANCE: f64 = 0.1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Position {
    pub page: usize,
    pub layer: usize,
    pub index: usize,
}

enum Edit {
    Insert(Position, Arc<Element>),
    Remove(Position),
}

pub struct Editor {
    pub document: Document,
    path: Option<PathBuf>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// Length of `undo` at the last save. `None` if that state cannot be reached anymore.
    saved: Option<usize>,
}

impl Editor {
    /// An empty document with a single A4 page.
    pub fn new() -> Self {
        Self::with(
            Document {
                pages: vec![Page::default()],
                ..Document::default()
            },
            None,
        )
    }

    fn with(document: Document, path: Option<PathBuf>) -> Self {
        Self {
            document,
            path,
            undo: vec![],
            redo: vec![],
            saved: Some(0),
        }
    }

    /// Also returns the problems found while reading.
    pub fn open(path: &Path) -> Result<(Self, Vec<String>), vertex_xopp::LoadError> {
        let loaded = vertex_xopp::load(path)?;
        let target = loaded.safe_to_overwrite.then(|| path.to_owned());
        Ok((Self::with(loaded.document, target), loaded.warnings))
    }

    /// Where the document can be saved without asking.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_modified(&self) -> bool {
        self.saved != Some(self.undo.len())
    }

    pub fn save(&mut self, path: &Path) -> Result<(), vertex_xopp::SaveError> {
        vertex_xopp::save(&self.document, path)?;
        self.path = Some(path.to_owned());
        self.saved = Some(self.undo.len());
        Ok(())
    }

    /// Returns the inverse, and the element that was added or removed.
    fn apply(&mut self, edit: Edit) -> (Edit, Arc<Element>) {
        match edit {
            Edit::Insert(at, element) => {
                self.document.pages[at.page].layers[at.layer]
                    .elements
                    .insert(at.index, element.clone());
                (Edit::Remove(at), element)
            }
            Edit::Remove(at) => {
                let element = self.document.pages[at.page].layers[at.layer]
                    .elements
                    .remove(at.index);
                (Edit::Insert(at, element.clone()), element)
            }
        }
    }

    fn perform(&mut self, edit: Edit) -> Arc<Element> {
        if self.saved.is_some_and(|saved| saved > self.undo.len()) {
            self.saved = None;
        }
        self.redo.clear();
        let (inverse, element) = self.apply(edit);
        self.undo.push(inverse);
        element
    }

    /// Adds to the topmost layer.
    pub fn add(&mut self, page: usize, element: Arc<Element>) {
        let Some(target) = self.document.pages.get_mut(page) else {
            return;
        };
        if target.layers.is_empty() {
            target.layers.push(Default::default());
        }
        let layer = target.layers.len() - 1;
        let index = target.layers[layer].elements.len();
        self.perform(Edit::Insert(Position { page, layer, index }, element));
    }

    pub fn remove(&mut self, position: Position) -> Arc<Element> {
        self.perform(Edit::Remove(position))
    }

    /// Returns the page that changed, and the element that was added or removed.
    pub fn undo(&mut self) -> Option<(usize, Arc<Element>)> {
        let edit = self.undo.pop()?;
        let page = edit.page();
        let (inverse, element) = self.apply(edit);
        self.redo.push(inverse);
        Some((page, element))
    }

    /// Returns the page that changed, and the element that was added or removed.
    pub fn redo(&mut self) -> Option<(usize, Arc<Element>)> {
        let edit = self.redo.pop()?;
        let page = edit.page();
        let (inverse, element) = self.apply(edit);
        self.undo.push(inverse);
        Some((page, element))
    }

    /// Topmost stroke within `radius` of a point.
    pub fn stroke_at(&self, page: usize, point: [f64; 2], radius: f64) -> Option<Position> {
        let layers = &self.document.pages.get(page)?.layers;
        layers
            .iter()
            .enumerate()
            .rev()
            .find_map(|(layer, content)| {
                let index = content
                    .elements
                    .iter()
                    .rposition(|element| match &**element {
                        Element::Stroke(stroke) => touches(stroke, point, radius),
                        _ => false,
                    })?;
                Some(Position { page, layer, index })
            })
    }
}

impl Edit {
    fn page(&self) -> usize {
        match self {
            Edit::Insert(at, _) | Edit::Remove(at) => at.page,
        }
    }
}

fn touches(stroke: &Stroke, [x, y]: [f64; 2], radius: f64) -> bool {
    let reach = radius + stroke.width / 2.0;
    let near = |a: &[f64; 2], b: &[f64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx * dx + dy * dy;
        let t = if length > 0.0 {
            ((x - a[0]) * dx + (y - a[1]) * dy) / length
        } else {
            0.0
        };
        let t = t.clamp(0.0, 1.0);
        (a[0] + t * dx - x).hypot(a[1] + t * dy - y) <= reach
    };
    stroke
        .points
        .windows(2)
        .any(|pair| near(&pair[0], &pair[1]))
}

/// A stroke that is still being written.
pub struct Draft {
    pub page: usize,
    pub stroke: Stroke,
    /// The pressure of the last point belongs to the segment that follows it.
    pressure: Option<f64>,
}

impl Draft {
    /// `pressure` is `None` for devices that do not measure it.
    pub fn new(
        page: usize,
        tool: Tool,
        color: Color,
        width: f64,
        point: [f64; 2],
        pressure: Option<f64>,
    ) -> Self {
        let pressure = pressure.filter(|_| tool == Tool::Pen);
        let stroke = Stroke {
            tool,
            color,
            width,
            points: vec![point],
            ..Stroke::default()
        };
        Self {
            page,
            stroke,
            pressure,
        }
    }

    pub fn push(&mut self, point: [f64; 2], pressure: Option<f64>) {
        let last = self.stroke.points[self.stroke.points.len() - 1];
        if (point[0] - last[0]).hypot(point[1] - last[1]) < MIN_DISTANCE {
            return;
        }
        if let Some(current) = self.pressure {
            self.stroke
                .widths
                .push(self.stroke.width * current.max(MIN_PRESSURE));
            self.pressure = pressure.or(self.pressure);
        }
        self.stroke.points.push(point);
    }

    /// Turns a tap into a dot.
    pub fn finish(mut self) -> (usize, Stroke) {
        if self.stroke.points.len() == 1 {
            let [x, y] = self.stroke.points[0];
            self.push([x + MIN_DISTANCE, y], None);
        }
        (self.page, self.stroke)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(y: f64) -> Arc<Element> {
        let mut draft = Draft::new(0, Tool::Pen, Color::hex(0), 2.0, [0.0, y], None);
        draft.push([10.0, y], None);
        Arc::new(Element::Stroke(draft.finish().1))
    }

    #[test]
    fn undo_restores_order() {
        let mut editor = Editor::new();
        (0..3).for_each(|i| editor.add(0, line(f64::from(i) * 20.0)));
        let before = editor.document.pages.clone();
        editor.remove(editor.stroke_at(0, [5.0, 20.5], 1.0).unwrap());
        assert_eq!(editor.stroke_at(0, [5.0, 20.5], 1.0), None);
        assert_eq!(editor.undo(), Some((0, line(20.0))));
        assert_eq!(editor.document.pages, before);
        (0..3).for_each(|_| assert!(editor.undo().is_some()));
        assert_eq!(editor.undo(), None);
        (0..3).for_each(|_| assert!(editor.redo().is_some()));
        assert_eq!(editor.document.pages, before);
    }

    #[test]
    fn modification_state_follows_undo() {
        let path = std::env::temp_dir().join(format!("vertex-editor-{}.xopp", std::process::id()));
        let mut editor = Editor::new();
        assert!(!editor.is_modified());
        editor.add(0, line(0.0));
        assert!(editor.is_modified());
        editor.save(&path).unwrap();
        assert!(!editor.is_modified());
        editor.undo();
        assert!(editor.is_modified());
        editor.redo();
        assert!(!editor.is_modified());
        // The saved state is lost once history takes another turn.
        editor.undo();
        editor.add(0, line(5.0));
        assert!(editor.is_modified());

        let (reopened, warnings) = Editor::open(&path).unwrap();
        assert!(warnings.is_empty() && reopened.path() == Some(path.as_path()));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pressure_sets_the_width_of_each_segment() {
        let mut draft = Draft::new(0, Tool::Pen, Color::hex(0), 2.0, [0.0, 0.0], Some(0.5));
        draft.push([1.0, 0.0], Some(1.0));
        draft.push([1.01, 0.0], Some(0.2));
        draft.push([2.0, 0.0], Some(0.0));
        draft.push([3.0, 0.0], Some(0.0));
        let stroke = draft.finish().1;
        assert_eq!(stroke.points.len(), 4);
        assert_eq!(stroke.widths, [1.0, 2.0, 2.0 * MIN_PRESSURE]);

        let tap = Draft::new(0, Tool::Pen, Color::hex(0), 2.0, [0.0, 0.0], Some(0.5))
            .finish()
            .1;
        assert_eq!((tap.points.len(), tap.widths.len()), (2, 1));
    }
}
