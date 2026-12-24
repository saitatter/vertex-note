// SPDX-License-Identifier: AGPL-3.0-or-later
//! Keeps the visible parts of the pages as images, which are drawn on a thread of their own.
//!
//! The window never waits for a drawing. Until one is ready, it shows what is there: the parts that were drawn for the
//! previous zoom level, or before the page was edited. New strokes are added to the existing images right away.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};

use gpui::RenderImage;
use vertex_edit::{Editor, Event, PageId};
use vertex_render::{Area, Bitmap, Renderer};
use vertex_xopp::{Element, Page, Rect, Stroke};

/// Larger ones would share the memory of the graphics card less efficiently in GPUI.
const TILE: u32 = 512;
/// Parts within this distance of the window are drawn in advance, in pixels.
const AHEAD: f32 = TILE as f32;
/// Parts are forgotten beyond this distance.
const KEEP: f32 = 3.0 * AHEAD;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    page: PageId,
    /// Bits of the scale, as floating point numbers cannot be hashed.
    scale: u32,
    column: u32,
    row: u32,
}

impl Key {
    fn scale(&self) -> f32 {
        f32::from_bits(self.scale)
    }

    fn area(&self, page: &Page) -> Area {
        let whole = Area::page(page, self.scale());
        let (left, top) = (self.column * TILE, self.row * TILE);
        Area {
            left,
            top,
            width: TILE.min(whole.width - left),
            height: TILE.min(whole.height - top),
        }
    }
}

/// The window in pixels, relative to the top left corner of a page.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl View {
    fn grow(self, by: f32) -> Self {
        Self {
            left: self.left - by,
            top: self.top - by,
            width: self.width + 2.0 * by,
            height: self.height + 2.0 * by,
        }
    }

    fn tiles(self, id: PageId, page: &Page, scale: f32) -> impl Iterator<Item = Key> + use<> {
        let whole = Area::page(page, scale);
        let range = |from: f32, length: f32, limit: u32| {
            let end = (from + length).ceil().clamp(0.0, limit as f32) as u32;
            let start = from.floor().clamp(0.0, limit as f32) as u32;
            if start < end {
                start / TILE..end.div_ceil(TILE)
            } else {
                0..0
            }
        };
        let columns = range(self.left, self.width, whole.width);
        let rows = range(self.top, self.height, whole.height);
        rows.flat_map(move |row| {
            columns.clone().map(move |column| Key {
                page: id,
                scale: scale.to_bits(),
                column,
                row,
            })
        })
    }

    /// Square of the distance between the centers of a tile and of the window.
    fn distance(&self, key: &Key) -> f32 {
        let center = |index: u32| (index as f32 + 0.5) * TILE as f32;
        let x = center(key.column) - self.left - self.width / 2.0;
        let y = center(key.row) - self.top - self.height / 2.0;
        x * x + y * y
    }
}

struct Job {
    key: Key,
    page: Arc<Page>,
    revision: usize,
}

pub struct Drawn {
    key: Key,
    area: Area,
    revision: usize,
    /// `None` if this part cannot be drawn.
    image: Option<Arc<RenderImage>>,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    current: Option<(Key, usize)>,
    closed: bool,
}

/// The thread that draws. It ends once this is dropped.
struct Worker(Arc<(Mutex<Queue>, Condvar)>);

impl Worker {
    fn start(pdf: Option<Arc<Vec<u8>>>, results: async_channel::Sender<Drawn>) -> Self {
        let shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let queue = shared.clone();
        std::thread::spawn(move || {
            let mut renderer = Renderer::with_pdf(pdf.clone());
            while let Some(Job {
                key,
                page,
                revision,
            }) = next_job(&queue)
            {
                let area = key.area(&page);
                let draw = || to_image(renderer.area(&page, area, key.scale())?);
                let image = catch_unwind(AssertUnwindSafe(draw)).unwrap_or_else(|_| {
                    renderer = Renderer::with_pdf(pdf.clone());
                    None
                });
                let drawn = Drawn {
                    key,
                    area,
                    revision,
                    image,
                };
                if results.send_blocking(drawn).is_err() {
                    return;
                }
            }
        });
        Self(shared)
    }

    /// Replaces everything that was requested before and has not been started.
    fn request(&self, mut jobs: VecDeque<Job>) {
        let (queue, ready) = &*self.0;
        let mut queue = queue.lock().unwrap();
        jobs.retain(|job| queue.current != Some((job.key, job.revision)));
        queue.jobs = jobs;
        ready.notify_one();
    }
}

fn next_job((queue, ready): &(Mutex<Queue>, Condvar)) -> Option<Job> {
    let mut queue = queue.lock().unwrap();
    queue.current = None;
    loop {
        if queue.closed {
            return None;
        }
        if let Some(job) = queue.jobs.pop_front() {
            queue.current = Some((job.key, job.revision));
            return Some(job);
        }
        queue = ready.wait(queue).unwrap();
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let (queue, ready) = &*self.0;
        queue.lock().unwrap().closed = true;
        ready.notify_one();
    }
}

fn swap_red_and_blue(pixels: &mut [u8]) {
    let pixels = pixels.as_chunks_mut::<4>().0;
    pixels.iter_mut().for_each(|pixel| pixel.swap(0, 2));
}

/// GPUI expects BGRA. Pages are opaque, so there is no alpha to undo.
pub fn to_image(bitmap: Bitmap) -> Option<Arc<RenderImage>> {
    let (width, height) = (bitmap.width(), bitmap.height());
    let mut pixels = bitmap.take();
    swap_red_and_blue(&mut pixels);
    let pixels = image::RgbaImage::from_raw(width, height, pixels)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

fn with_stroke(
    image: &RenderImage,
    stroke: &Stroke,
    area: Area,
    scale: f32,
) -> Option<Arc<RenderImage>> {
    let mut bitmap = Bitmap::new(area.width, area.height)?;
    bitmap.data_mut().copy_from_slice(image.as_bytes(0)?);
    swap_red_and_blue(bitmap.data_mut());
    vertex_render::draw_stroke(&mut bitmap, stroke, area, scale);
    to_image(bitmap)
}

struct Change {
    /// `None` if unknown.
    bounds: Option<Rect>,
    /// The new element, if one was added on top of the others.
    added: Option<Arc<Element>>,
}

struct Tile {
    area: Area,
    image: Option<Arc<RenderImage>>,
    /// Number of changes the page had when this was drawn.
    revision: usize,
    /// Number of changes that were considered since.
    seen: usize,
    /// Has to be drawn again, because of a change that cannot be added to the image.
    outdated: bool,
}

impl Tile {
    /// Replaced images are added to `unused`.
    fn update(&mut self, changes: &[Change], scale: f32, unused: &mut Vec<Arc<RenderImage>>) {
        for change in &changes[self.seen..] {
            let bounds = change.bounds.as_ref();
            if bounds.is_some_and(|bounds| !self.area.intersects(bounds, scale)) {
                continue;
            }
            match (change.added.as_deref(), &self.image) {
                (Some(Element::Stroke(stroke)), Some(image)) => {
                    let image = with_stroke(image, stroke, self.area, scale);
                    unused.extend(std::mem::replace(&mut self.image, image));
                }
                _ => self.outdated = true,
            }
        }
        self.seen = changes.len();
    }
}

/// Part of a page to be painted.
pub struct Painted {
    pub area: Area,
    /// Differs from the current one for parts that are a substitute until the right ones are drawn.
    pub scale: f32,
    pub image: Arc<RenderImage>,
}

/// The images of one document.
pub struct Tiles {
    worker: Worker,
    tiles: HashMap<Key, Tile>,
    changes: HashMap<PageId, Vec<Change>>,
    /// What the worker gets, with the number of changes.
    snapshots: HashMap<PageId, (usize, Arc<Page>)>,
    /// Elements that are not drawn, as the window shows them in another way.
    hidden: Option<(PageId, Vec<Arc<Element>>)>,
    scale: u32,
    /// Scale of the tiles that are shown until those of the current scale are complete.
    substitute: Option<u32>,
    /// Whether the window is covered by tiles of the current scale.
    complete: bool,
    requested: Vec<(Key, usize)>,
    unused: Vec<Arc<RenderImage>>,
}

impl Tiles {
    /// Whatever arrives at the receiver has to be passed to [`Self::insert`].
    pub fn new(editor: &Editor) -> (Self, async_channel::Receiver<Drawn>) {
        let (sender, results) = async_channel::unbounded();
        let pdf = editor
            .document()
            .pdf
            .as_ref()
            .and_then(|pdf| pdf.data.clone());
        let tiles = Self {
            worker: Worker::start(pdf, sender),
            tiles: HashMap::new(),
            changes: HashMap::new(),
            snapshots: HashMap::new(),
            hidden: None,
            scale: 0,
            substitute: None,
            complete: false,
            requested: vec![],
            unused: vec![],
        };
        (tiles, results)
    }

    /// Has to be told about everything that happens to the document.
    pub fn update(&mut self, event: Event) {
        match event {
            Event::Added(page, element) => {
                let bounds = vertex_render::bounds(&element).ok();
                let added = Some(element);
                self.push(page, Change { bounds, added });
            }
            Event::Changed(page, elements) => {
                for element in elements {
                    let bounds = vertex_render::bounds(&element).ok();
                    self.push(
                        page,
                        Change {
                            bounds,
                            added: None,
                        },
                    );
                }
            }
            Event::Redraw(page) => self.push(
                page,
                Change {
                    bounds: None,
                    added: None,
                },
            ),
        }
    }

    pub fn hide(&mut self, hidden: Option<(PageId, Vec<Arc<Element>>)>) {
        let same = match (&hidden, &self.hidden) {
            (None, None) => true,
            (Some((page, new)), Some((old_page, old))) => {
                let mut pairs = new.iter().zip(old);
                page == old_page
                    && new.len() == old.len()
                    && pairs.all(|(new, old)| Arc::ptr_eq(new, old))
            }
            _ => false,
        };
        if same {
            return;
        }
        let old = std::mem::replace(&mut self.hidden, hidden.clone());
        for (page, elements) in old.into_iter().chain(hidden) {
            self.update(Event::Changed(page, elements));
        }
    }

    /// Whether everything that is shown of a page is up to date.
    pub fn is_current(&self, page: PageId) -> bool {
        let mut tiles = self.tiles.iter();
        self.complete
            && tiles
                .all(|(key, tile)| key.page != page || key.scale != self.scale || !tile.outdated)
    }

    /// Number of changes of a page.
    pub fn revision(&self, page: PageId) -> usize {
        self.changes.get(&page).map_or(0, Vec::len)
    }

    fn push(&mut self, page: PageId, change: Change) {
        let changes = self.changes.entry(page).or_default();
        changes.push(change);
        for (key, tile) in self.tiles.iter_mut().filter(|(key, _)| key.page == page) {
            tile.update(changes, key.scale(), &mut self.unused);
        }
    }

    pub fn insert(&mut self, drawn: Drawn) {
        let Drawn {
            key,
            area,
            revision,
            image,
        } = drawn;
        let old = self.tiles.get(&key);
        let superseded = old.is_some_and(|old| !old.outdated || old.revision >= revision);
        if key.scale != self.scale || superseded {
            // Was never shown, so there is nothing to free.
            return;
        }
        let mut tile = Tile {
            area,
            image,
            revision,
            seen: revision,
            outdated: false,
        };
        let changes = self.changes.get(&key.page).map_or(&[][..], Vec::as_slice);
        tile.update(changes, key.scale(), &mut self.unused);
        let old = self.tiles.insert(key, tile);
        self.unused.extend(old.and_then(|old| old.image));
    }

    /// Requests what is missing, and forgets what is far away. `views` contains the window relative to every page.
    pub fn prepare(&mut self, editor: &Editor, scale: f32, views: &[View]) {
        if scale.to_bits() != self.scale {
            // Zooming goes through many scales. Only a complete one is worth to be kept.
            if self.complete || self.substitute.is_none() {
                self.substitute = Some(self.scale);
            }
            self.scale = scale.to_bits();
        }
        let pages = || {
            let pages = editor.ids().iter().zip(editor.pages());
            pages.zip(views).map(|((id, page), view)| (*id, page, view))
        };
        let mut visible = pages().flat_map(|(id, page, view)| view.tiles(id, page, scale));
        self.complete = visible.all(|key| self.tiles.contains_key(&key));
        if self.complete {
            self.substitute = None;
        }

        let kept: HashSet<Key> = pages()
            .flat_map(|(id, page, view)| view.grow(KEEP).tiles(id, page, scale))
            .collect();
        let shown: HashSet<PageId> = pages()
            .filter(|(id, page, view)| view.tiles(*id, page, scale).next().is_some())
            .map(|(id, ..)| id)
            .collect();
        let substitute = self.substitute;
        let forgotten = self.tiles.extract_if(|key, _| {
            let substitutes = substitute == Some(key.scale) && shown.contains(&key.page);
            !kept.contains(key) && !substitutes
        });
        let images = forgotten.filter_map(|(_, tile)| tile.image);
        self.unused.extend(images);

        let mut missing: Vec<(bool, f32, Key)> = pages()
            .flat_map(|(id, page, view)| {
                let keys = view.grow(AHEAD).tiles(id, page, scale);
                let visible: HashSet<_> = view.tiles(id, page, scale).collect();
                keys.map(move |key| (!visible.contains(&key), view.distance(&key), key))
            })
            .filter(|(_, _, key)| self.tiles.get(key).is_none_or(|tile| tile.outdated))
            .collect();
        missing.sort_by(|a, b| {
            let distance = a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal);
            a.0.cmp(&b.0).then(distance)
        });
        let revision = |key: &Key| self.changes.get(&key.page).map_or(0, Vec::len);
        let requested: Vec<_> = missing.iter().map(|(_, _, k)| (*k, revision(k))).collect();
        if requested == self.requested {
            return;
        }
        let sources: HashMap<_, _> = pages().map(|(id, page, _)| (id, page)).collect();
        let jobs = requested.iter().map(|&(key, revision)| {
            let copy = || {
                let mut page = sources[&key.page].clone();
                if let Some((_, hidden)) = self.hidden.as_ref().filter(|(id, _)| *id == key.page) {
                    let hidden: HashSet<_> = hidden.iter().map(Arc::as_ptr).collect();
                    for layer in &mut page.layers {
                        layer
                            .elements
                            .retain(|element| !hidden.contains(&Arc::as_ptr(element)));
                    }
                }
                (revision, Arc::new(page))
            };
            let snapshot = self.snapshots.entry(key.page).or_insert_with(copy);
            if snapshot.0 != revision {
                *snapshot = copy();
            }
            Job {
                key,
                page: snapshot.1.clone(),
                revision,
            }
        });
        self.worker.request(jobs.collect());
        self.requested = requested;
    }

    /// What there is of a page, from bottom to top.
    pub fn images(&self, page: PageId) -> Vec<Painted> {
        let of_scale = |scale: u32| {
            let tiles = self.tiles.iter();
            tiles.filter(move |(key, _)| key.page == page && key.scale == scale)
        };
        let substitutes = self.substitute.into_iter().flat_map(of_scale);
        let tiles = substitutes.chain(of_scale(self.scale));
        let painted = tiles.filter_map(|(key, tile)| {
            Some(Painted {
                area: tile.area,
                scale: key.scale(),
                image: tile.image.clone()?,
            })
        });
        painted.collect()
    }

    /// All images, to be freed before the document is closed.
    pub fn take_all(&mut self) -> Vec<Arc<RenderImage>> {
        let images = self.tiles.drain().filter_map(|(_, tile)| tile.image);
        self.unused.extend(images);
        self.take_unused()
    }

    /// Images that will not be painted anymore, and should be freed.
    pub fn take_unused(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.unused)
    }
}

/// Like [`to_image`], for bitmaps that are transparent.
pub fn to_sprite(mut bitmap: Bitmap) -> Option<Arc<RenderImage>> {
    for pixel in bitmap.data_mut().as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            let color = (u32::from(*channel) * 255 + alpha / 2).checked_div(alpha);
            *channel = color.unwrap_or(0).min(255) as u8;
        }
    }
    to_image(bitmap)
}

type Task = Box<dyn FnOnce(&mut Renderer) + Send>;

/// Another thread, for drawings other than those of the visible pages.
pub struct Artist(std::sync::mpsc::Sender<Task>);

impl Artist {
    pub fn start(pdf: Option<Arc<Vec<u8>>>) -> Self {
        let (sender, tasks) = std::sync::mpsc::channel::<Task>();
        std::thread::spawn(move || {
            let mut renderer = Renderer::with_pdf(pdf.clone());
            for task in tasks {
                if catch_unwind(AssertUnwindSafe(|| task(&mut renderer))).is_err() {
                    renderer = Renderer::with_pdf(pdf.clone());
                }
            }
        });
        Self(sender)
    }

    /// The result never arrives if drawing fails.
    pub fn draw<T: Send + 'static>(
        &self,
        task: impl FnOnce(&mut Renderer) -> T + Send + 'static,
    ) -> async_channel::Receiver<T> {
        let (sender, result) = async_channel::bounded(1);
        let _ = self.0.send(Box::new(move |renderer| {
            let _ = sender.send_blocking(task(renderer));
        }));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vertex_xopp::Color;

    const WINDOW: View = View {
        left: 0.0,
        top: 0.0,
        width: 600.0,
        height: 400.0,
    };

    fn stroke(y: f64) -> Arc<Element> {
        Arc::new(Element::Stroke(Stroke {
            color: Color::hex(0xff0000),
            width: 6.0,
            points: vec![[10.0, y], [500.0, y]],
            ..Stroke::default()
        }))
    }

    struct Fixture {
        editor: Editor,
        tiles: Tiles,
        results: async_channel::Receiver<Drawn>,
    }

    impl Fixture {
        fn new() -> Self {
            let mut editor = Editor::new();
            editor.insert_pages(1, vec![Page::default()]);
            let (tiles, results) = Tiles::new(&editor);
            Self {
                editor,
                tiles,
                results,
            }
        }

        /// The second page is far below the first one.
        fn prepare(&mut self, scale: f32, window: View) {
            let below = View {
                top: window.top - 5000.0,
                ..window
            };
            self.tiles.prepare(&self.editor, scale, &[window, below]);
        }

        /// Runs until nothing is missing.
        fn settle(&mut self, scale: f32, window: View) {
            self.prepare(scale, window);
            while !self.tiles.requested.is_empty() {
                let drawn = self.results.recv_blocking().unwrap();
                self.tiles.insert(drawn);
                self.prepare(scale, window);
            }
        }

        fn edit(&mut self, edit: impl FnOnce(&mut Editor)) {
            edit(&mut self.editor);
            let events = self.editor.take_events();
            events
                .into_iter()
                .for_each(|event| self.tiles.update(event));
        }

        fn add(&mut self, element: Arc<Element>) {
            self.edit(|editor| editor.add(0, "Write", vec![element]));
        }

        fn remove_first(&mut self) {
            self.edit(|editor| {
                editor.edit_page(0, "Erase", |page| drop(page.layers[0].elements.remove(0)));
            });
        }

        /// Color on the first page, given in page units.
        fn color(&self, x: f64, y: f64) -> Option<[u8; 3]> {
            self.tiles
                .images(self.editor.ids()[0])
                .into_iter()
                .rev()
                .find_map(|painted| {
                    let Area {
                        left,
                        top,
                        width,
                        height,
                    } = painted.area;
                    let pixel = |value: f64| (value * f64::from(painted.scale)) as u32;
                    let x = pixel(x).checked_sub(left).filter(|x| *x < width)?;
                    let y = pixel(y).checked_sub(top).filter(|y| *y < height)?;
                    let start = ((y * width + x) * 4) as usize;
                    let pixels = painted.image.as_bytes(0).unwrap();
                    Some([pixels[start + 2], pixels[start + 1], pixels[start]])
                })
        }
    }

    const RED: Option<[u8; 3]> = Some([255, 0, 0]);
    const WHITE: Option<[u8; 3]> = Some([255; 3]);

    #[test]
    fn draws_what_is_visible_first_and_only_what_is_near() {
        let mut fixture = Fixture::new();
        fixture.prepare(2.0, WINDOW);
        let requested = &fixture.tiles.requested;
        let position = |key: &Key| (key.column, key.row);
        let mut first: Vec<_> = requested[..2]
            .iter()
            .map(|(key, _)| position(key))
            .collect();
        first.sort();
        assert_eq!(first, [(0, 0), (1, 0)]);
        assert!(
            requested
                .iter()
                .all(|(key, _)| key.page == fixture.editor.ids()[0])
        );
        assert_eq!(requested.len(), 3 * 2);
        assert_eq!(fixture.color(20.0, 20.0), None);
        fixture.settle(2.0, WINDOW);
        assert_eq!(fixture.color(20.0, 20.0), WHITE);

        let end = View {
            top: 4000.0,
            ..WINDOW
        };
        fixture.settle(2.0, end);
        assert!(fixture.tiles.tiles.is_empty());
        assert_eq!(fixture.tiles.take_unused().len(), 3 * 2);
    }

    #[test]
    fn strokes_appear_at_once_and_disappear_when_redrawn() {
        let mut fixture = Fixture::new();
        fixture.settle(1.0, WINDOW);
        fixture.add(stroke(100.0));
        assert_eq!(fixture.color(50.0, 100.0), RED);
        fixture.prepare(1.0, WINDOW);
        assert!(fixture.tiles.requested.is_empty());

        fixture.remove_first();
        assert_eq!(fixture.color(50.0, 100.0), RED);
        fixture.settle(1.0, WINDOW);
        assert_eq!(fixture.color(50.0, 100.0), WHITE);
    }

    #[test]
    fn only_the_changed_part_is_drawn_again() {
        let mut fixture = Fixture::new();
        fixture.add(stroke(100.0));
        fixture.settle(1.0, WINDOW);
        fixture.remove_first();
        fixture.prepare(1.0, WINDOW);
        let rows = fixture.tiles.requested.iter().map(|(key, _)| key.row);
        assert_eq!(rows.collect::<HashSet<_>>(), HashSet::from([0]));
    }

    #[test]
    fn drawings_keep_the_strokes_that_were_added_meanwhile() {
        let mut fixture = Fixture::new();
        fixture.add(stroke(100.0));
        fixture.prepare(1.0, WINDOW);
        // The drawings that arrive were requested before these changes.
        let drawn: Vec<_> = (0..4)
            .map(|_| fixture.results.recv_blocking().unwrap())
            .collect();
        fixture.add(stroke(200.0));
        drawn
            .into_iter()
            .for_each(|drawn| fixture.tiles.insert(drawn));
        assert_eq!(fixture.color(50.0, 100.0), RED);
        assert_eq!(fixture.color(50.0, 200.0), RED);
        fixture.prepare(1.0, WINDOW);
        assert!(fixture.tiles.requested.is_empty());
    }

    #[test]
    fn late_drawings_do_not_bring_removed_strokes_back_for_good() {
        let mut fixture = Fixture::new();
        fixture.add(stroke(100.0));
        fixture.prepare(1.0, WINDOW);
        fixture.remove_first();
        fixture.settle(1.0, WINDOW);
        assert_eq!(fixture.color(50.0, 100.0), WHITE);
    }

    #[test]
    fn moved_pages_are_not_drawn_again() {
        let mut fixture = Fixture::new();
        fixture.add(stroke(100.0));
        fixture.settle(1.0, WINDOW);
        fixture.edit(|editor| editor.move_page(0, 1));
        let page = fixture.editor.ids()[1];
        assert_eq!(fixture.tiles.images(page).len(), 4);
        assert!(fixture.tiles.tiles.values().all(|tile| !tile.outdated));
    }

    #[test]
    fn the_previous_zoom_level_is_shown_until_the_new_one_is_ready() {
        let mut fixture = Fixture::new();
        fixture.add(stroke(100.0));
        fixture.settle(1.0, WINDOW);
        // Nothing of the scales in between gets ready.
        for scale in [1.1, 1.2, 1.3] {
            fixture.prepare(scale, WINDOW);
            assert_eq!(fixture.color(50.0, 100.0), RED);
        }
        fixture.settle(1.3, WINDOW);
        assert_eq!(fixture.color(50.0, 100.0), RED);
        assert!(
            fixture
                .tiles
                .images(fixture.editor.ids()[0])
                .iter()
                .all(|p| p.scale == 1.3)
        );
    }

    #[test]
    fn hidden_elements_are_not_drawn() {
        let mut fixture = Fixture::new();
        let element = stroke(200.0);
        fixture.editor.add(0, "Write", vec![element.clone()]);
        fixture.settle(1.0, WINDOW);
        let page = fixture.editor.ids()[0];
        let red = |fixture: &Fixture| {
            let images = fixture.tiles.images(page);
            let mut pixels = images.iter().flat_map(|tile| {
                let bytes = tile.image.as_bytes(0).unwrap();
                bytes.as_chunks::<4>().0.iter()
            });
            pixels.any(|pixel| pixel[0] == 0)
        };
        assert!(red(&fixture) && fixture.tiles.is_current(page));
        fixture.tiles.hide(Some((page, vec![element.clone()])));
        assert!(!fixture.tiles.is_current(page));
        fixture.settle(1.0, WINDOW);
        assert!(!red(&fixture));
        fixture.tiles.hide(Some((page, vec![element])));
        assert!(fixture.tiles.is_current(page));
        fixture.tiles.hide(None);
        fixture.settle(1.0, WINDOW);
        assert!(red(&fixture));
    }
}
