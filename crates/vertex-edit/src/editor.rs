// SPDX-License-Identifier: AGPL-3.0-or-later
//! The open document and its undo history.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vertex_render::Renderer;
use vertex_xopp::{Background, Document, Element, Layer, Page, PdfSource, SaveError};

use crate::touches;

/// Longer side of the picture in the document, in pixels.
const PREVIEW_SIZE: f64 = 128.0;

/// Identifies a page for as long as the document is open, wherever it is moved.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct PageId(u64);

/// Where an element is. Only valid until the next edit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Position {
    pub page: usize,
    pub layer: usize,
    pub index: usize,
}

/// What has to be drawn again.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Added on top of everything else on the page.
    Added(PageId, Arc<Element>),
    /// Something was added, removed, or replaced where these elements are.
    Changed(PageId, Vec<Arc<Element>>),
    /// Everything about the page may have changed.
    Redraw(PageId),
}

type Entry = (PageId, Page);

/// Holds both states, so that it can be applied in either direction.
#[derive(Debug)]
enum Edit {
    Elements {
        page: PageId,
        layer: usize,
        at: usize,
        before: Vec<Arc<Element>>,
        after: Vec<Arc<Element>>,
    },
    Page {
        page: PageId,
        before: Box<Page>,
        after: Box<Page>,
    },
    Pages {
        at: usize,
        before: Vec<Entry>,
        after: Vec<Entry>,
    },
}

fn directory_of(path: Option<&Path>) -> PathBuf {
    let directory = path.and_then(Path::parent).unwrap_or(Path::new(""));
    std::path::absolute(directory).unwrap_or_else(|_| directory.to_owned())
}

/// The part of two lists that differs: where it starts, and its length in both of them.
fn difference<T>(a: &[T], b: &[T], same: impl Fn(&T, &T) -> bool) -> (usize, usize, usize) {
    let start = a.iter().zip(b).take_while(|(a, b)| same(a, b)).count();
    let (rest_a, rest_b) = (a[start..].iter().rev(), b[start..].iter().rev());
    let end = rest_a.zip(rest_b).take_while(|(a, b)| same(a, b)).count();
    (start, a.len() - start - end, b.len() - start - end)
}

impl Edit {
    /// The edits that turn one state of a page into another.
    fn between(id: PageId, before: Page, after: Page) -> Vec<Self> {
        let same_layer = |(a, b): (&Layer, &Layer)| a.name == b.name && a.visible == b.visible;
        let only_elements = before.width == after.width
            && before.height == after.height
            && before.background == after.background
            && before.background_name == after.background_name
            && before.background_visible == after.background_visible
            && before.layers.len() == after.layers.len()
            && before.layers.iter().zip(&after.layers).all(same_layer);
        if !only_elements {
            return vec![Self::Page {
                page: id,
                before: Box::new(before),
                after: Box::new(after),
            }];
        }
        let layers = before.layers.iter().zip(&after.layers).enumerate();
        let edits = layers.filter_map(|(layer, (before, after))| {
            let (before, after) = (&before.elements, &after.elements);
            let (at, removed, inserted) = difference(before, after, Arc::ptr_eq);
            (removed + inserted > 0).then(|| Self::Elements {
                page: id,
                layer,
                at,
                before: before[at..at + removed].to_vec(),
                after: after[at..at + inserted].to_vec(),
            })
        });
        edits.collect()
    }
}

struct Step {
    /// Identifies the state after this step. Never used again for a different one.
    state: u64,
    name: &'static str,
    edits: Vec<Edit>,
}

/// A document that is about to be written.
pub struct Snapshot {
    document: Document,
    path: PathBuf,
    directory: PathBuf,
    state: u64,
}

/// Tells [`Editor::finish_save`] what was written where.
#[derive(Clone, Debug)]
pub struct Saved {
    pub path: PathBuf,
    state: u64,
}

impl Snapshot {
    pub fn write(mut self) -> Result<Saved, SaveError> {
        let to = directory_of(Some(&self.path));
        self.document.rebase(&self.directory, &to);
        self.document.preview = self.preview().or(self.document.preview);
        vertex_xopp::save(&self.document, &self.path)?;
        Ok(Saved {
            path: self.path,
            state: self.state,
        })
    }

    fn preview(&self) -> Option<Vec<u8>> {
        let page = self.document.pages.first()?;
        let scale = PREVIEW_SIZE / page.width.max(page.height);
        let bitmap = Renderer::new(&self.document).page(page, scale as f32)?;
        bitmap.encode_png().ok()
    }
}

pub struct Editor {
    document: Document,
    /// Of the pages of the document, in the same order.
    ids: Vec<PageId>,
    next_id: u64,
    /// Layers that are written on. The topmost one for pages that are not listed.
    layers: HashMap<PageId, usize>,
    path: Option<PathBuf>,
    /// Relative references to files start here.
    directory: PathBuf,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Edits become part of the last step while this is set.
    grouped: Option<Group>,
    /// State of the document in its file, see [`Step::state`]. 0 is the state it was opened in.
    saved: Option<u64>,
    last_state: u64,
    /// Increases with every change, including undo.
    revision: u64,
    events: Vec<Event>,
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    /// Nothing was changed yet, so the last step belongs to something else.
    Empty,
    Started,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

impl Editor {
    /// An empty document with a single A4 page.
    pub fn new() -> Self {
        let document = Document {
            pages: vec![Page::default()],
            ..Document::default()
        };
        Self::with(document, None)
    }

    /// `path` is where the document can be saved without asking.
    pub fn with(document: Document, path: Option<PathBuf>) -> Self {
        let count = document.pages.len() as u64;
        Self {
            document,
            ids: (0..count).map(PageId).collect(),
            next_id: count,
            layers: HashMap::new(),
            directory: directory_of(path.as_deref()),
            path,
            undo: vec![],
            redo: vec![],
            grouped: None,
            saved: Some(0),
            last_state: 0,
            revision: 0,
            events: vec![],
        }
    }

    /// Also returns the problems found while reading.
    pub fn open(path: &Path) -> Result<(Self, Vec<String>), vertex_xopp::LoadError> {
        let loaded = vertex_xopp::load(path)?;
        let target = loaded.safe_to_overwrite.then(|| path.to_owned());
        let mut editor = Self::with(loaded.document, target);
        editor.directory = directory_of(Some(path));
        Ok((editor, loaded.warnings))
    }

    /// A new document that shows the pages of a PDF.
    pub fn annotate(path: &Path, data: Arc<Vec<u8>>, sizes: &[[f64; 2]]) -> Self {
        let pages = sizes
            .iter()
            .enumerate()
            .map(|(page, [width, height])| Page {
                width: *width,
                height: *height,
                background: Background::Pdf { page },
                ..Page::default()
            });
        let document = Document {
            pdf: Some(PdfSource {
                path: std::path::absolute(path).unwrap_or_else(|_| path.to_owned()),
                attached: false,
                data: Some(data),
            }),
            pages: pages.collect(),
            ..Document::default()
        };
        Self::with(document, None)
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn pages(&self) -> &[Page] {
        &self.document.pages
    }

    pub fn ids(&self) -> &[PageId] {
        &self.ids
    }

    pub fn index_of(&self, page: PageId) -> Option<usize> {
        self.ids.iter().position(|id| *id == page)
    }

    /// Where the document can be saved without asking.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_modified(&self) -> bool {
        self.saved != Some(self.state())
    }

    fn state(&self) -> u64 {
        self.undo.last().map_or(0, |step| step.state)
    }

    /// Opens a backup, which counts as an unsaved document.
    pub fn recover(path: &Path) -> Result<Self, vertex_xopp::LoadError> {
        let mut document = vertex_xopp::load(path)?.document;
        document.rebase(&directory_of(Some(path)), Path::new(""));
        let mut editor = Self::with(document, None);
        editor.saved = None;
        Ok(editor)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The document as it is now, to be written to `path` by any thread.
    pub fn snapshot(&self, path: &Path) -> Snapshot {
        Snapshot {
            document: self.document.clone(),
            path: path.to_owned(),
            directory: self.directory.clone(),
            state: self.state(),
        }
    }

    /// Has to be called once a snapshot was written, unless it is only a backup.
    pub fn finish_save(&mut self, saved: &Saved) {
        self.rebase(directory_of(Some(&saved.path)));
        self.path = Some(saved.path.clone());
        self.saved = Some(saved.state);
    }

    pub fn save(&mut self, path: &Path) -> Result<(), SaveError> {
        let saved = self.snapshot(path).write()?;
        self.finish_save(&saved);
        Ok(())
    }

    fn rebase(&mut self, to: PathBuf) {
        let from = std::mem::replace(&mut self.directory, to);
        let to = &self.directory;
        self.document.rebase(&from, to);
        let steps = self.undo.iter_mut().chain(&mut self.redo);
        for edit in steps.flat_map(|step| &mut step.edits) {
            match edit {
                Edit::Elements { .. } => {}
                Edit::Page { before, after, .. } => {
                    before.rebase(&from, to);
                    after.rebase(&from, to);
                }
                Edit::Pages { before, after, .. } => {
                    let pages = before.iter_mut().chain(after);
                    pages.for_each(|(_, page)| page.rebase(&from, to));
                }
            }
        }
    }

    /// Everything that changed since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    // History

    fn apply(&mut self, edit: &Edit, forward: bool) {
        match edit {
            Edit::Elements {
                page,
                layer,
                at,
                before,
                after,
            } => {
                let (old, new) = if forward {
                    (before, after)
                } else {
                    (after, before)
                };
                let Some(index) = self.index_of(*page) else {
                    return;
                };
                let layers = &mut self.document.pages[index].layers;
                let is_top = layers[layer + 1..].iter().all(|l| l.elements.is_empty());
                let elements = &mut layers[*layer].elements;
                elements.splice(*at..at + old.len(), new.iter().cloned());
                let on_top = is_top && at + new.len() == elements.len();
                if !layers[*layer].visible {
                    return;
                }
                if old.is_empty() && on_top {
                    let added = new
                        .iter()
                        .map(|element| Event::Added(*page, element.clone()));
                    self.events.extend(added);
                } else {
                    let changed = old.iter().chain(new).cloned().collect();
                    self.events.push(Event::Changed(*page, changed));
                }
            }
            Edit::Page {
                page,
                before,
                after,
            } => {
                if let Some(index) = self.index_of(*page) {
                    self.document.pages[index] = *if forward { after } else { before }.clone();
                    self.events.push(Event::Redraw(*page));
                }
            }
            Edit::Pages { at, before, after } => {
                let (old, new) = if forward {
                    (before, after)
                } else {
                    (after, before)
                };
                let range = *at..at + old.len();
                let looks = |page: &Page| {
                    let layers = page.layers.iter().map(|layer| layer.visible);
                    layers.chain([page.background_visible]).collect::<Vec<_>>()
                };
                let ids = self.ids[range.clone()].iter().copied();
                let shown: HashMap<_, _> = ids
                    .zip(self.document.pages[range.clone()].iter().map(looks))
                    .collect();
                self.ids
                    .splice(range.clone(), new.iter().map(|(id, _)| *id));
                let pages = new.iter().map(|(_, page)| page.clone());
                self.document.pages.splice(range, pages);
                // Pages that were only moved look the same, unless another layer was visible at that time.
                let redraw = new
                    .iter()
                    .filter(|(id, page)| shown.get(id) != Some(&looks(page)));
                self.events.extend(redraw.map(|(id, _)| Event::Redraw(*id)));
            }
        }
    }

    /// Edits belong to the same step from here on, until [`Self::end_group`].
    pub fn begin_group(&mut self) {
        self.grouped = Some(Group::Empty);
    }

    pub fn end_group(&mut self) {
        self.grouped = None;
    }

    fn perform(&mut self, name: &'static str, edits: Vec<Edit>) {
        if edits.is_empty() {
            return;
        }
        self.redo.clear();
        edits.iter().for_each(|edit| self.apply(edit, true));
        self.revision += 1;
        self.last_state += 1;
        match (self.grouped, self.undo.last_mut()) {
            (Some(Group::Started), Some(step)) => {
                step.edits.extend(edits);
                step.state = self.last_state;
            }
            (grouped, _) => {
                self.grouped = grouped.map(|_| Group::Started);
                let state = self.last_state;
                self.undo.push(Step { state, name, edits });
            }
        }
    }

    /// Returns the page that changed.
    pub fn undo(&mut self) -> Option<PageId> {
        self.grouped = None;
        let step = self.undo.pop()?;
        step.edits
            .iter()
            .rev()
            .for_each(|edit| self.apply(edit, false));
        self.revision += 1;
        let page = self.changed_page(&step);
        self.redo.push(step);
        page
    }

    /// Returns the page that changed.
    pub fn redo(&mut self) -> Option<PageId> {
        self.grouped = None;
        let step = self.redo.pop()?;
        step.edits.iter().for_each(|edit| self.apply(edit, true));
        self.revision += 1;
        let page = self.changed_page(&step);
        self.undo.push(step);
        page
    }

    fn changed_page(&self, step: &Step) -> Option<PageId> {
        let page = match step.edits.first()? {
            Edit::Elements { page, .. } | Edit::Page { page, .. } => *page,
            Edit::Pages { at, .. } => *self.ids.get(*at).or(self.ids.last())?,
        };
        self.index_of(page).map(|_| page)
    }

    /// What would be undone.
    pub fn undo_name(&self) -> Option<&'static str> {
        self.undo.last().map(|step| step.name)
    }

    /// What would be redone.
    pub fn redo_name(&self) -> Option<&'static str> {
        self.redo.last().map(|step| step.name)
    }

    // Pages

    /// Changes anything about a page. Returns whether something changed.
    pub fn edit_page(
        &mut self,
        page: usize,
        name: &'static str,
        edit: impl FnOnce(&mut Page),
    ) -> bool {
        let (Some(before), Some(id)) = (self.document.pages.get(page), self.ids.get(page)) else {
            return false;
        };
        let mut after = before.clone();
        edit(&mut after);
        let edits = Edit::between(*id, before.clone(), after);
        let changed = !edits.is_empty();
        self.perform(name, edits);
        changed
    }

    fn replace_pages(&mut self, name: &'static str, at: usize, count: usize, new: Vec<Entry>) {
        let range = at..at + count;
        let old = self.ids[range.clone()].iter().copied();
        let edit = Edit::Pages {
            at,
            before: old
                .zip(self.document.pages[range].iter().cloned())
                .collect(),
            after: new,
        };
        self.perform(name, vec![edit]);
    }

    pub fn insert_pages(&mut self, at: usize, pages: Vec<Page>) {
        if pages.is_empty() || at > self.ids.len() {
            return;
        }
        let ids = self.next_id..;
        self.next_id += pages.len() as u64;
        let pages = ids.map(PageId).zip(pages).collect();
        self.replace_pages("Insert page", at, 0, pages);
    }

    /// A document keeps at least one page.
    pub fn remove_page(&mut self, at: usize) {
        if self.ids.len() > 1 && at < self.ids.len() {
            self.replace_pages("Delete page", at, 1, vec![]);
        }
    }

    /// The copy follows the original.
    pub fn duplicate_page(&mut self, at: usize) {
        let Some(mut page) = self.document.pages.get(at).cloned() else {
            return;
        };
        // Selections tell elements by their identity.
        for element in page.layers.iter_mut().flat_map(|layer| &mut layer.elements) {
            *element = Arc::new(Element::clone(element));
        }
        self.insert_pages(at + 1, vec![page]);
    }

    /// `to` is the index the page has afterwards.
    pub fn move_page(&mut self, from: usize, to: usize) {
        if from == to || from.max(to) >= self.ids.len() {
            return;
        }
        let (start, end) = (from.min(to), from.max(to) + 1);
        let ids = self.ids[start..end].iter().copied();
        let mut pages: Vec<_> = ids
            .zip(self.document.pages[start..end].iter().cloned())
            .collect();
        let moved = pages.remove(from - start);
        pages.insert(to - start, moved);
        self.replace_pages("Move page", start, end - start, pages);
    }

    // Layers

    /// The layer that is written on.
    pub fn layer(&self, page: usize) -> usize {
        let Some(id) = self.ids.get(page) else {
            return 0;
        };
        let top = self.document.pages[page].layers.len().saturating_sub(1);
        self.layers.get(id).map_or(top, |layer| top.min(*layer))
    }

    pub fn select_layer(&mut self, page: usize, layer: usize) {
        if let Some(id) = self.ids.get(page) {
            self.layers.insert(*id, layer);
        }
    }

    /// Adds a layer above the current one, and selects it.
    pub fn add_layer(&mut self, page: usize) {
        let at = self
            .document
            .pages
            .get(page)
            .map_or(0, |page| page.layers.len());
        let at = at.min(self.layer(page) + 1);
        if self.edit_page(page, "Add layer", |page| {
            page.layers.insert(at, Layer::default());
        }) {
            self.select_layer(page, at);
        }
    }

    /// A page keeps at least one layer.
    pub fn remove_layer(&mut self, page: usize, layer: usize) {
        let changed = self.edit_page(page, "Delete layer", |page| {
            if page.layers.len() > 1 && layer < page.layers.len() {
                page.layers.remove(layer);
            }
        });
        if changed {
            let selected = self.layer(page);
            self.select_layer(
                page,
                selected - usize::from(selected >= layer && selected > 0),
            );
        }
    }

    pub fn move_layer(&mut self, page: usize, from: usize, to: usize) {
        let changed = self.edit_page(page, "Move layer", |page| {
            if from.max(to) < page.layers.len() {
                let layer = page.layers.remove(from);
                page.layers.insert(to, layer);
            }
        });
        if changed {
            self.select_layer(page, to);
        }
    }

    pub fn rename_layer(&mut self, page: usize, layer: usize, name: Option<String>) {
        self.edit_page(page, "Rename layer", |page| {
            if let Some(layer) = page.layers.get_mut(layer) {
                layer.name = name;
            }
        });
    }

    /// Is not saved in documents, and thus not part of the undo history.
    pub fn show_layer(&mut self, page: usize, layer: usize, visible: bool) {
        let pages = &mut self.document.pages;
        if let Some(layer) = pages
            .get_mut(page)
            .and_then(|page| page.layers.get_mut(layer))
            && layer.visible != visible
        {
            layer.visible = visible;
            self.events.push(Event::Redraw(self.ids[page]));
        }
    }

    /// Is not saved either.
    pub fn show_background(&mut self, page: usize, visible: bool) {
        if let Some(own) = self.document.pages.get_mut(page)
            && own.background_visible != visible
        {
            own.background_visible = visible;
            self.events.push(Event::Redraw(self.ids[page]));
        }
    }

    // Elements

    /// Adds to the current layer, which becomes visible.
    pub fn add(&mut self, page: usize, name: &'static str, elements: Vec<Arc<Element>>) {
        if page >= self.ids.len() || elements.is_empty() {
            return;
        }
        let layer = self.layer(page);
        self.show_layer(page, layer, true);
        self.edit_page(page, name, |page| {
            if page.layers.is_empty() {
                page.layers.push(Layer::default());
            }
            page.layers[layer].elements.extend(elements);
        });
    }

    /// Puts others in the place of an element.
    pub fn replace(&mut self, name: &'static str, at: Position, elements: Vec<Arc<Element>>) {
        self.edit_page(at.page, name, |page| {
            let layer = page.layers.get_mut(at.layer);
            if let Some(layer) = layer.filter(|layer| at.index < layer.elements.len()) {
                layer.elements.splice(at.index..=at.index, elements);
            }
        });
    }

    pub fn element(&self, at: Position) -> Option<&Arc<Element>> {
        let layer = self.document.pages.get(at.page)?.layers.get(at.layer)?;
        layer.elements.get(at.index)
    }

    /// The topmost visible element that fulfills a condition.
    pub fn find(
        &self,
        page: usize,
        mut condition: impl FnMut(&Element) -> bool,
    ) -> Option<Position> {
        let layers = self.document.pages.get(page)?.layers.iter().enumerate();
        let mut visible = layers.rev().filter(|(_, layer)| layer.visible);
        visible.find_map(|(layer, content)| {
            let index = content
                .elements
                .iter()
                .rposition(|element| condition(element))?;
            Some(Position { page, layer, index })
        })
    }

    /// Topmost stroke within `radius` of a point.
    pub fn stroke_at(&self, page: usize, point: [f64; 2], radius: f64) -> Option<Position> {
        self.find(page, |element| match element {
            Element::Stroke(stroke) => touches(stroke, point, radius),
            _ => false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vertex_xopp::{Background, BackgroundImage, Stroke};

    fn line(y: f64) -> Arc<Element> {
        Arc::new(Element::Stroke(Stroke {
            width: 2.0,
            points: vec![[0.0, y], [10.0, y]],
            ..Stroke::default()
        }))
    }

    fn with_lines(count: usize) -> Editor {
        let mut editor = Editor::new();
        (0..count).for_each(|i| editor.add(0, "Write", vec![line(i as f64 * 20.0)]));
        editor
    }

    #[test]
    fn hiding_the_background_changes_only_the_look() {
        let mut editor = Editor::new();
        editor.show_background(0, false);
        editor.show_background(7, false);
        assert!(!editor.pages()[0].background_visible);
        assert!(!editor.is_modified() && editor.undo_name().is_none());
        assert!(matches!(editor.take_events()[..], [Event::Redraw(_)]));
    }

    #[test]
    fn undo_restores_order() {
        let mut editor = with_lines(3);
        let before = editor.pages().to_vec();
        editor.replace(
            "Erase",
            editor.stroke_at(0, [5.0, 20.5], 1.0).unwrap(),
            vec![],
        );
        assert_eq!(editor.stroke_at(0, [5.0, 20.5], 1.0), None);
        assert_eq!(editor.undo(), Some(PageId(0)));
        assert_eq!(editor.pages(), before);
        (0..3).for_each(|_| assert!(editor.undo().is_some()));
        assert_eq!(editor.undo(), None);
        (0..3).for_each(|_| assert!(editor.redo().is_some()));
        assert_eq!(editor.pages(), before);
    }

    #[test]
    fn modification_state_follows_undo() {
        let path = std::env::temp_dir().join(format!("vertex-editor-{}.xopp", std::process::id()));
        let mut editor = Editor::new();
        assert!(!editor.is_modified());
        editor.add(0, "Write", vec![line(0.0)]);
        assert!(editor.is_modified());
        editor.save(&path).unwrap();
        assert!(!editor.is_modified());
        editor.undo();
        assert!(editor.is_modified());
        editor.redo();
        assert!(!editor.is_modified());
        // The saved state is lost once history takes another turn.
        editor.undo();
        editor.add(0, "Write", vec![line(5.0)]);
        assert!(editor.is_modified());

        let (reopened, warnings) = Editor::open(&path).unwrap();
        assert!(warnings.is_empty() && reopened.path() == Some(path.as_path()));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn references_survive_saving_elsewhere() {
        let root = std::env::temp_dir().join(format!("vertex-move-{}", std::process::id()));
        std::fs::create_dir_all(root.join("elsewhere")).unwrap();
        std::fs::write(root.join("paper.png"), "not read").unwrap();
        let mut editor = Editor::new();
        editor.edit_page(0, "Background", |page| {
            page.background = Background::Image(BackgroundImage {
                path: "paper.png".into(),
                attached: false,
                data: None,
            });
        });
        let source = root.join("a.xopp");
        editor.directory = root.clone();
        editor.save(&source).unwrap();
        let path = |editor: &Editor| match &editor.pages()[0].background {
            Background::Image(image) => image.path.clone(),
            _ => panic!(),
        };
        let (mut editor, _) = Editor::open(&source).unwrap();
        assert_eq!(path(&editor), Path::new("paper.png"));
        editor.edit_page(0, "Resize", |page| page.width = 100.0);
        editor.save(&root.join("elsewhere/b.xopp")).unwrap();
        assert_eq!(path(&editor), root.join("paper.png"));
        editor.undo();
        assert_eq!(path(&editor), root.join("paper.png"));
        let (editor, warnings) = Editor::open(&root.join("elsewhere/b.xopp")).unwrap();
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(path(&editor), root.join("paper.png"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn changes_while_saving_are_noticed() {
        let path =
            std::env::temp_dir().join(format!("vertex-snapshot-{}.xopp", std::process::id()));
        let mut editor = with_lines(1);
        let snapshot = editor.snapshot(&path);
        editor.add(0, "Write", vec![line(20.0)]);
        let saved = snapshot.write().unwrap();
        editor.finish_save(&saved);
        assert!(editor.is_modified());
        editor.undo();
        assert!(!editor.is_modified());
        let (written, _) = Editor::open(&path).unwrap();
        // Sizes are rounded in the file.
        assert_eq!(written.pages()[0].layers, editor.pages()[0].layers);
        assert!(written.document().preview.is_some());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn saving_within_a_group_is_noticed() {
        let path = std::env::temp_dir().join(format!("vertex-group-{}.xopp", std::process::id()));
        let mut editor = Editor::new();
        editor.begin_group();
        editor.add(0, "Write", vec![line(0.0)]);
        editor.save(&path).unwrap();
        editor.add(0, "Write", vec![line(20.0)]);
        assert!(editor.is_modified());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn groups_are_undone_at_once() {
        let mut editor = with_lines(3);
        let before = editor.pages().to_vec();
        editor.begin_group();
        for y in [40.0, 0.0, 20.0] {
            editor.replace("Erase", editor.stroke_at(0, [5.0, y], 1.0).unwrap(), vec![]);
        }
        editor.end_group();
        assert!(editor.pages()[0].layers[0].elements.is_empty());
        assert_eq!(editor.undo_name(), Some("Erase"));
        editor.undo();
        assert_eq!(editor.pages(), before);
        editor.redo();
        assert!(editor.pages()[0].layers[0].elements.is_empty());
        editor.undo();
        editor.undo();
        assert_eq!(editor.pages()[0].layers[0].elements.len(), 2);
    }

    #[test]
    fn pages_keep_their_identity() {
        let mut editor = with_lines(1);
        let page = |width| Page {
            width,
            ..Page::default()
        };
        editor.insert_pages(1, vec![page(1.0), page(2.0)]);
        editor.move_page(0, 2);
        let widths = |editor: &Editor| {
            editor
                .pages()
                .iter()
                .map(|p| p.width as i32)
                .collect::<Vec<_>>()
        };
        assert_eq!(widths(&editor), [1, 2, 595]);
        assert_eq!(editor.index_of(PageId(0)), Some(2));
        editor.move_page(2, 1);
        assert_eq!(widths(&editor), [1, 595, 2]);
        editor.remove_page(1);
        assert_eq!(editor.index_of(PageId(0)), None);
        // Edits of pages refer to where these were at that time.
        (0..5).for_each(|_| assert!(editor.undo().is_some()));
        assert_eq!((widths(&editor), editor.undo()), (vec![595], None));
        while editor.redo().is_some() {}
        assert_eq!(widths(&editor), [1, 2]);
        editor.remove_page(0);
        editor.remove_page(0);
        assert_eq!(widths(&editor), [2]);
    }

    #[test]
    fn layers() {
        let mut editor = with_lines(1);
        editor.add_layer(0);
        assert_eq!(editor.layer(0), 1);
        editor.add(0, "Write", vec![line(50.0)]);
        editor.select_layer(0, 0);
        editor.add(0, "Write", vec![line(70.0)]);
        let counts = |editor: &Editor| {
            editor.pages()[0]
                .layers
                .iter()
                .map(|l| l.elements.len())
                .collect::<Vec<_>>()
        };
        assert_eq!(counts(&editor), [2, 1]);
        editor.move_layer(0, 0, 1);
        assert_eq!((counts(&editor), editor.layer(0)), (vec![1, 2], 1));

        editor.show_layer(0, 1, false);
        assert_eq!(editor.stroke_at(0, [5.0, 0.0], 1.0), None);
        assert!(editor.stroke_at(0, [5.0, 50.0], 1.0).is_some());
        editor.add(0, "Write", vec![line(90.0)]);
        assert!(editor.pages()[0].layers[1].visible);

        editor.remove_layer(0, 1);
        assert_eq!((counts(&editor), editor.layer(0)), (vec![1], 0));
        editor.remove_layer(0, 0);
        assert_eq!(counts(&editor), [1]);
        while editor.undo().is_some() {}
        assert_eq!(counts(&editor), [0]);
    }

    #[test]
    fn events_tell_what_to_draw() {
        let mut editor = with_lines(2);
        let page = PageId(0);
        assert!(matches!(
            &editor.take_events()[..],
            [Event::Added(..), Event::Added(..)]
        ));
        editor.add_layer(0);
        assert_eq!(editor.take_events(), [Event::Redraw(page)]);
        editor.add(0, "Write", vec![line(50.0)]);
        assert!(matches!(&editor.take_events()[..], [Event::Added(..)]));
        // Something is above this one.
        editor.select_layer(0, 0);
        editor.add(0, "Write", vec![line(70.0)]);
        assert_eq!(
            editor.take_events(),
            [Event::Changed(page, vec![line(70.0)])]
        );
        editor.undo();
        assert_eq!(
            editor.take_events(),
            [Event::Changed(page, vec![line(70.0)])]
        );
    }
}
