// SPDX-License-Identifier: AGPL-3.0-or-later
//! Selections, what can be done with them, and the clipboard.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use vertex_geometry::{ObjectId, Vec2, encloses};
use vertex_render::TextRenderer;
use vertex_xopp::{Document, Element, Layer, Page, Rect};

use crate::transform::{Transform, corners, transformed};
use crate::{Editor, PageId, Position, touches};

/// Some elements of a page. They are recognized by identity, so edits of other elements do not matter.
#[derive(Clone, Debug)]
pub struct Selection {
    pub page: PageId,
    pub elements: Vec<Arc<Element>>,
}

/// Which layers are considered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layers {
    Current,
    Visible,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrange {
    Front,
    Forward,
    Backward,
    Back,
}

/// The place an element takes on the page.
pub fn frame(element: &Element, texts: &mut TextRenderer) -> Rect {
    vertex_render::bounds(element).unwrap_or_else(|text| texts.frame(text))
}

pub fn union(frames: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    frames.into_iter().reduce(|a, b| Rect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    })
}

fn is_at(element: &Element, point: [f64; 2], radius: f64, texts: &mut TextRenderer) -> bool {
    let position = Vec2::new(point[0], point[1]);
    match element {
        Element::Stroke(stroke) => {
            let outline = || -> Vec<_> {
                stroke
                    .points
                    .iter()
                    .map(|p| Vec2::new(p[0], p[1]))
                    .collect()
            };
            touches(stroke, point, radius)
                || stroke.fill.is_some() && encloses(&outline(), position)
        }
        Element::Geometry(geometry) => geometry.object.part_at(position, radius).is_some(),
        _ => {
            let frame = frame(element, texts);
            let within = |from: f64, to: f64, at: f64| (from - radius..=to + radius).contains(&at);
            within(frame.left, frame.right, point[0]) && within(frame.top, frame.bottom, point[1])
        }
    }
}

impl Editor {
    fn select_where(
        &self,
        page: usize,
        layers: Layers,
        mut condition: impl FnMut(&Element) -> bool,
    ) -> Option<Selection> {
        let current = self.layer(page);
        let considered = self.pages().get(page)?.layers.iter().enumerate();
        let considered = considered.filter(|(index, layer)| {
            layer.visible && (layers == Layers::Visible || *index == current)
        });
        let elements: Vec<_> = considered
            .flat_map(|(_, layer)| &layer.elements)
            .filter(|element| condition(element))
            .cloned()
            .collect();
        (!elements.is_empty()).then(|| Selection {
            page: self.ids()[page],
            elements,
        })
    }

    /// Everything that is completely inside of an outline.
    pub fn select_within(
        &self,
        page: usize,
        outline: &[[f64; 2]],
        layers: Layers,
        texts: &mut TextRenderer,
    ) -> Option<Selection> {
        let outline: Vec<_> = outline.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        let inside = |[x, y]: &[f64; 2]| encloses(&outline, Vec2::new(*x, *y));
        self.select_where(page, layers, |element| match element {
            Element::Stroke(stroke) => stroke.points.iter().all(inside),
            Element::Geometry(geometry) => {
                let object = &geometry.object;
                let lines = object.edges().iter().flat_map(|e| object.flatten_edge(e));
                let points = object.vertices().iter().map(|v| v.position).chain(lines);
                points.into_iter().all(|p| inside(&[p.x, p.y]))
            }
            _ => corners(&frame(element, texts)).iter().all(inside),
        })
    }

    pub fn select_all(&self, page: usize, layers: Layers) -> Option<Selection> {
        self.select_where(page, layers, |_| true)
    }

    /// The topmost element at a point.
    pub fn select_at(
        &self,
        page: usize,
        point: [f64; 2],
        radius: f64,
        layers: Layers,
        texts: &mut TextRenderer,
    ) -> Option<Selection> {
        let mut found =
            self.select_where(page, layers, |element| is_at(element, point, radius, texts))?;
        found.elements.drain(..found.elements.len() - 1);
        Some(found)
    }

    pub fn is_at(
        &self,
        element: &Element,
        point: [f64; 2],
        radius: f64,
        texts: &mut TextRenderer,
    ) -> bool {
        is_at(element, point, radius, texts)
    }

    /// Whether everything is still where it was selected. Not the case after some were deleted or replaced.
    pub fn is_valid(&self, selection: &Selection) -> bool {
        self.positions(selection).len() == selection.elements.len()
    }

    pub fn positions(&self, selection: &Selection) -> Vec<Position> {
        let Some(page) = self.index_of(selection.page) else {
            return vec![];
        };
        let selected: HashSet<_> = selection.elements.iter().map(Arc::as_ptr).collect();
        let layers = self.pages()[page].layers.iter().enumerate();
        let positions = layers.flat_map(|(layer, content)| {
            let elements = content.elements.iter().enumerate();
            elements
                .filter(|(_, element)| selected.contains(&Arc::as_ptr(element)))
                .map(move |(index, _)| Position { page, layer, index })
        });
        positions.collect()
    }

    fn change_layers(&mut self, name: &'static str, page: PageId, change: impl Fn(&mut Layer)) {
        if let Some(index) = self.index_of(page) {
            self.edit_page(index, name, |page| page.layers.iter_mut().for_each(change));
        }
    }

    pub fn delete(&mut self, selection: &Selection) {
        self.delete_as("Delete", selection);
    }

    pub fn delete_as(&mut self, name: &'static str, selection: &Selection) {
        let selected: HashSet<_> = selection.elements.iter().map(Arc::as_ptr).collect();
        self.change_layers(name, selection.page, |layer| {
            layer
                .elements
                .retain(|e| !selected.contains(&Arc::as_ptr(e)));
        });
    }

    /// Replaces those elements that `change` returns something for. Returns the elements that are there afterwards.
    pub fn change(
        &mut self,
        name: &'static str,
        selection: &Selection,
        change: impl Fn(&Element) -> Option<Element>,
    ) -> Selection {
        let changed = selection
            .elements
            .iter()
            .map(|element| change(element).map_or_else(|| element.clone(), Arc::new));
        let changed: Vec<_> = changed.collect();
        self.change_layers(name, selection.page, |layer| {
            for element in &mut layer.elements {
                let mut pairs = selection.elements.iter().zip(&changed);
                if let Some((_, new)) = pairs.find(|(old, _)| Arc::ptr_eq(old, element)) {
                    *element = new.clone();
                }
            }
        });
        Selection {
            page: selection.page,
            elements: changed,
        }
    }

    pub fn transform(&mut self, selection: &Selection, transform: Transform) -> Selection {
        self.change("Transform", selection, |element| {
            Some(transformed(element, transform))
        })
    }

    /// Moves elements to another page.
    pub fn transfer(
        &mut self,
        selection: &Selection,
        page: usize,
        transform: Transform,
    ) -> Option<Selection> {
        let elements = selection.elements.iter();
        let elements: Vec<_> = elements
            .map(|e| Arc::new(transformed(e, transform)))
            .collect();
        self.begin_group();
        self.delete_as("Move", selection);
        self.add(page, "Move", elements.clone());
        self.end_group();
        Some(Selection {
            page: *self.ids().get(page)?,
            elements,
        })
    }

    /// Changes what covers what.
    pub fn arrange(&mut self, selection: &Selection, arrange: Arrange) {
        let selected: HashSet<_> = selection.elements.iter().map(Arc::as_ptr).collect();
        let is_selected = |element: &Arc<Element>| selected.contains(&Arc::as_ptr(element));
        self.change_layers("Arrange", selection.page, |layer| {
            let elements = &mut layer.elements;
            match arrange {
                Arrange::Front => elements.sort_by_key(|e| is_selected(e)),
                Arrange::Back => elements.sort_by_key(|e| !is_selected(e)),
                Arrange::Forward => {
                    for index in (1..elements.len()).rev() {
                        if is_selected(&elements[index - 1]) && !is_selected(&elements[index]) {
                            elements.swap(index - 1, index);
                        }
                    }
                }
                Arrange::Backward => {
                    for index in 1..elements.len() {
                        if is_selected(&elements[index]) && !is_selected(&elements[index - 1]) {
                            elements.swap(index - 1, index);
                        }
                    }
                }
            }
        });
    }

    /// Moves elements on top of another layer, which gets selected.
    pub fn move_to_layer(&mut self, selection: &Selection, layer: usize) {
        let Some(page) = self.index_of(selection.page) else {
            return;
        };
        if layer >= self.pages()[page].layers.len() {
            return;
        }
        let positions = self.positions(selection);
        self.edit_page(page, "Move to layer", |page| {
            let mut moved: Vec<_> = positions
                .iter()
                .rev()
                .map(|at| page.layers[at.layer].elements.remove(at.index))
                .collect();
            moved.reverse();
            page.layers[layer].elements.extend(moved);
        });
        self.select_layer(page, layer);
    }

    /// An identity for new geometry that nothing else in the document has.
    pub fn new_object_id(&self) -> ObjectId {
        let elements = self.pages().iter().flat_map(|page| &page.layers);
        let ids =
            elements
                .flat_map(|layer| &layer.elements)
                .filter_map(|element| match &**element {
                    Element::Geometry(geometry) => Some(geometry.object.id.0),
                    _ => None,
                });
        let used: HashSet<_> = ids.collect();
        let highest = used.iter().max().copied().unwrap_or(0);
        let next = highest.checked_add(1).filter(|id| *id != u64::MAX);
        let free = || (1..).find(|id| !used.contains(id)).unwrap_or(1);
        ObjectId(next.unwrap_or_else(free))
    }

    /// Adds copies, which are selected afterwards.
    pub fn paste(
        &mut self,
        page: usize,
        name: &'static str,
        elements: Vec<Element>,
    ) -> Option<Selection> {
        let id = *self.ids().get(page)?;
        let mut next = self.new_object_id().0;
        let elements: Vec<_> = elements
            .into_iter()
            .map(|mut element| {
                if let Element::Geometry(geometry) = &mut element {
                    geometry.object.id = ObjectId(next);
                    next = next.wrapping_add(1).max(1);
                }
                Arc::new(element)
            })
            .collect();
        self.add(page, name, elements.clone());
        (!elements.is_empty()).then_some(Selection { page: id, elements })
    }
}

/// Text form of elements, for the clipboard. Is a document, so other applications can make sense of it.
pub fn copy(elements: &[Arc<Element>]) -> String {
    let layer = Layer {
        elements: elements.to_vec(),
        ..Layer::default()
    };
    let page = Page {
        layers: vec![layer],
        ..Page::default()
    };
    vertex_xopp::to_xml(&Document {
        pages: vec![page],
        ..Document::default()
    })
}

/// What [`copy`] returned; empty if the text is something else.
pub fn parse(text: &str) -> Vec<Element> {
    let text = text.trim_start();
    if !text.starts_with("<?xml") || !text.contains("<xournal") {
        return vec![];
    }
    let Ok(loaded) = vertex_xopp::load_bytes(text.as_bytes(), Path::new("")) else {
        return vec![];
    };
    let pages = loaded.document.pages.into_iter();
    let elements = pages
        .flat_map(|page| page.layers)
        .flat_map(|layer| layer.elements);
    elements.map(Arc::unwrap_or_clone).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vertex_geometry::rectangle;
    use vertex_xopp::{Color, Geometry, Stroke, Text};

    fn line(y: f64) -> Element {
        Element::Stroke(Stroke {
            points: vec![[10.0, y], [20.0, y]],
            ..Stroke::default()
        })
    }

    fn square() -> Element {
        let object = rectangle(
            ObjectId(7),
            Vec2::new(30.0, 30.0),
            Vec2::new(40.0, 40.0),
            20,
        );
        Element::Geometry(Geometry {
            object,
            color: Color::BLACK,
            width: 1.0,
        })
    }

    fn text() -> Element {
        Element::Text(Text {
            text: "Hello\nworld".into(),
            font: "Sans".into(),
            size: 12.0,
            x: 100.0,
            y: 100.0,
            color: Color::BLACK,
            audio: None,
        })
    }

    fn editor() -> Editor {
        let mut editor = Editor::new();
        editor.paste(
            0,
            "Paste",
            vec![line(1.0), line(2.0), line(3.0), square(), text()],
        );
        editor
    }

    fn heights(editor: &Editor) -> Vec<f64> {
        let elements = editor.pages()[0].layers.iter().flat_map(|l| &l.elements);
        elements
            .filter_map(|e| match &**e {
                Element::Stroke(stroke) => Some(stroke.points[0][1]),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn selecting_by_place() {
        let (editor, mut texts) = (editor(), TextRenderer::new());
        let rect = |left, top, right, bottom| {
            corners(&Rect {
                left,
                top,
                right,
                bottom,
            })
        };
        let mut within = |outline: &[[f64; 2]]| {
            let found = editor.select_within(0, outline, Layers::Current, &mut texts);
            found.map_or(0, |s| s.elements.len())
        };
        assert_eq!(within(&rect(0.0, 0.0, 25.0, 2.5)), 2);
        assert_eq!(within(&rect(0.0, 0.0, 15.0, 9.0)), 0);
        assert_eq!(within(&rect(25.0, 25.0, 45.0, 45.0)), 1);
        assert_eq!(within(&rect(99.0, 99.0, 110.0, 110.0)), 0);
        assert_eq!(within(&rect(0.0, 0.0, 400.0, 400.0)), 5);

        let mut at = |x, y| {
            let found = editor.select_at(0, [x, y], 0.4, Layers::Current, &mut texts)?;
            Some(found.elements[0].clone())
        };
        assert_eq!(*at(15.0, 2.0).unwrap(), line(2.0));
        assert!(matches!(&*at(35.0, 35.0).unwrap(), Element::Geometry(_)));
        assert!(matches!(&*at(110.0, 120.0).unwrap(), Element::Text(_)));
        assert!(at(300.0, 300.0).is_none());
    }

    #[test]
    fn moving_can_be_undone() {
        let mut editor = editor();
        let before = editor.pages()[0].clone();
        let all = editor.select_all(0, Layers::Current).unwrap();
        let moved = editor.transform(&all, Transform::moved([0.0, 5.0]));
        assert_eq!(heights(&editor), [6.0, 7.0, 8.0]);
        assert!(editor.is_valid(&moved) && !editor.is_valid(&all));
        editor.undo();
        assert!(editor.is_valid(&all) && editor.pages()[0] == before);
        editor.delete(&all);
        assert!(heights(&editor).is_empty());
    }

    #[test]
    fn arranging_keeps_the_order_of_what_is_selected() {
        let mut editor = editor();
        let all = editor.select_all(0, Layers::Current).unwrap();
        let some = |indices: &[usize]| Selection {
            page: all.page,
            elements: indices.iter().map(|i| all.elements[*i].clone()).collect(),
        };
        let lines = some(&[3, 4]);
        editor.delete(&lines);
        for (selected, arrange, expected) in [
            (&[0, 1][..], Arrange::Forward, [3.0, 1.0, 2.0]),
            (&[0, 1][..], Arrange::Forward, [3.0, 1.0, 2.0]),
            (&[1][..], Arrange::Back, [2.0, 3.0, 1.0]),
            (&[0][..], Arrange::Backward, [2.0, 1.0, 3.0]),
            (&[1, 0][..], Arrange::Front, [3.0, 2.0, 1.0]),
        ] {
            editor.arrange(&some(selected), arrange);
            assert_eq!(heights(&editor), expected);
        }
    }

    #[test]
    fn elements_change_layers_and_pages() {
        let mut editor = editor();
        editor.add_layer(0);
        editor.insert_pages(1, vec![Page::default()]);
        editor.select_layer(0, 0);
        let mut first = editor.select_all(0, Layers::Current).unwrap();
        first.elements.truncate(2);
        editor.move_to_layer(&first, 1);
        assert_eq!(editor.pages()[0].layers[1].elements, first.elements);
        assert_eq!(heights(&editor), [3.0, 1.0, 2.0]);
        let moved = editor
            .transfer(&first, 1, Transform::moved([1.0, 0.0]))
            .unwrap();
        assert!(editor.is_valid(&moved) && heights(&editor) == [3.0]);
        editor.undo();
        assert!(editor.is_valid(&first));
    }

    #[test]
    fn the_clipboard_keeps_everything() {
        let elements = [line(1.0), square(), text()];
        let shared: Vec<_> = elements.iter().cloned().map(Arc::new).collect();
        assert_eq!(parse(&copy(&shared)), elements);
        assert!(parse("Hello").is_empty() && parse("<?xml version='1.0'?><svg/>").is_empty());

        let mut editor = editor();
        let pasted = editor.paste(0, "Paste", vec![square(), square()]).unwrap();
        let ids: HashSet<_> = editor.pages()[0].layers[0]
            .elements
            .iter()
            .filter_map(|e| match &**e {
                Element::Geometry(geometry) => Some(geometry.object.id),
                _ => None,
            })
            .collect();
        assert_eq!((pasted.elements.len(), ids.len()), (2, 3));
    }
}
