// SPDX-License-Identifier: AGPL-3.0-or-later
//! The part of the window that shows the pages: layout, scrolling, input, and painting.

use std::sync::Arc;

use gpui::*;
use vertex_edit::{Handle, Overlay, PageId, Pointer, Tool, Transform};
use vertex_geometry::SnapKind;
use vertex_xopp::{Background, Color, Rect, Stroke as Ink, Tool as InkTool};

use crate::shell::Shell;
use crate::tiles::{View, to_sprite};

const GAP: f32 = 16.0;
const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.1..=8.0;
/// Page units (1/72 inch) to logical pixels (1/96 inch).
pub const NATURAL_SIZE: f32 = 96.0 / 72.0;
/// Images of selections are not larger than this, in pixels.
const MAX_SPRITE: f64 = 4096.0;
pub const ACCENT: u32 = 0x2563eb;
const HIGHLIGHT: u32 = 0xf59e0b;

/// Selected elements while they are moved.
pub struct Sprite {
    page: PageId,
    /// Where the elements were when this was drawn.
    transform: Transform,
    /// Place of the image on the page, in page units.
    bounds: Rect,
    image: Arc<RenderImage>,
}

/// Shows what was just finished until the tiles contain it.
struct Landing {
    page: PageId,
    strokes: Vec<Ink>,
    sprite: Option<(Bounds<Pixels>, Arc<RenderImage>)>,
}

/// How the pages are shown.
pub struct Viewport {
    pub zoom: f32,
    /// Physical pixels per logical one.
    pub factor: f32,
    pub scroll: Point<Pixels>,
    /// Where the pages were drawn last, in window coordinates.
    pub canvas: Bounds<Pixels>,
    /// Chooses the zoom level as soon as the size of the window is known.
    pub fit: Option<bool>,
    panning: Option<Point<Pixels>>,
    sprite: Option<Sprite>,
    /// Where the sprite was painted last.
    last_place: Option<Bounds<Pixels>>,
    drawing_sprite: Option<Task<()>>,
    landing: Vec<Landing>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            factor: 1.0,
            scroll: Point::default(),
            canvas: Bounds::default(),
            fit: None,
            panning: None,
            sprite: None,
            last_place: None,
            drawing_sprite: None,
            landing: vec![],
        }
    }
}

pub struct PaintedPage {
    bounds: Bounds<Pixels>,
    /// Shown where nothing is drawn yet.
    paper: Rgba,
    images: Vec<(Bounds<Pixels>, Arc<RenderImage>)>,
    ink: Vec<(Vec<gpui::Path>, Rgba)>,
}

impl Viewport {
    /// For a document that was just opened.
    pub fn new() -> Self {
        Self {
            fit: Some(false),
            ..Self::default()
        }
    }

    pub fn scale(&self) -> f32 {
        self.zoom * NATURAL_SIZE
    }

    /// Images that must not be used after the document was closed.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.drawing_sprite = None;
        let sprite = self.sprite.take().map(|sprite| sprite.image);
        let landing = self.landing.drain(..).filter_map(|landing| landing.sprite);
        let landing = landing.map(|(_, image)| image);
        sprite.into_iter().chain(landing).collect()
    }
}

impl Shell {
    // Layout

    /// Position of every page relative to the top left corner of the canvas. Starts at physical pixels, as the
    /// drawings of the pages would get blurry otherwise.
    fn layout(&self) -> Vec<Bounds<Pixels>> {
        let view = &self.view;
        let scale = view.scale();
        let snap = |position: f32| px((position * view.factor).round() / view.factor);
        let mut top = GAP;
        let mut places = vec![];
        for row in self
            .session
            .editor
            .pages()
            .chunks(self.settings.columns.max(1))
        {
            let sizes: Vec<_> = row
                .iter()
                .map(|page| (page.width as f32 * scale, page.height as f32 * scale))
                .collect();
            let width = sizes.iter().map(|(width, _)| width + GAP).sum::<f32>() - GAP;
            let height = sizes.iter().map(|(_, height)| *height).fold(0.0, f32::max);
            let mut left = (view.canvas.size.width.as_f32() - width) / 2.0;
            for (width, height) in sizes {
                let origin = point(
                    snap(left + view.scroll.x.as_f32()),
                    snap(top + view.scroll.y.as_f32()),
                );
                places.push(Bounds {
                    origin,
                    size: size(px(width), px(height)),
                });
                left += width + GAP;
            }
            top += height + GAP;
        }
        places
    }

    fn clamp_scroll(&mut self) {
        let layout = self.layout();
        let bottom = layout.iter().map(|page| page.bottom().as_f32());
        let bottom = bottom.fold(0.0, f32::max);
        let left = layout.iter().map(|page| page.left().as_f32());
        let right = layout.iter().map(|page| page.right().as_f32());
        let width = right.fold(f32::MIN, f32::max) - left.fold(f32::MAX, f32::min) + 2.0 * GAP;
        let view = &mut self.view;
        let height = bottom - view.scroll.y.as_f32() + GAP;
        let spare = ((width - view.canvas.size.width.as_f32()) / 2.0).max(0.0);
        let lowest = (view.canvas.size.height.as_f32() - height).min(0.0);
        view.scroll.x = px(view.scroll.x.as_f32().clamp(-spare, spare));
        view.scroll.y = px(view.scroll.y.as_f32().clamp(lowest, 0.0));
    }

    /// The page that takes most of the window.
    pub fn current_page(&self) -> usize {
        let height = self.view.canvas.size.height.as_f32();
        let shown = |page: &Bounds<Pixels>| {
            page.bottom().as_f32().min(height) - page.top().as_f32().max(0.0)
        };
        let layout = self.layout();
        let mut best = 0;
        for (index, page) in layout.iter().enumerate() {
            if shown(page) > shown(&layout[best]) + 1.0 {
                best = index;
            }
        }
        best
    }

    /// The point of the current page that is in the middle of the window.
    pub fn center(&self) -> (usize, [f64; 2]) {
        let page = self.current_page();
        let Some(bounds) = self.layout().get(page).copied() else {
            return (0, [0.0, 0.0]);
        };
        let window = Bounds {
            origin: Point::default(),
            size: self.view.canvas.size,
        };
        let center = bounds.intersect(&window).center() - bounds.origin;
        let scale = self.view.scale();
        let unit = |length: Pixels| f64::from(length.as_f32() / scale);
        (page, [unit(center.x), unit(center.y)])
    }

    pub fn show_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.show_position(page, 0.0, cx);
    }

    /// Scrolls to a height of a page.
    pub fn show_position(&mut self, page: usize, y: f64, cx: &mut Context<Self>) {
        let layout = self.layout();
        if let Some(bounds) = layout.get(page.min(layout.len().saturating_sub(1))) {
            let offset = bounds.top().as_f32() + y as f32 * self.view.scale() - GAP;
            self.view.scroll.y -= px(offset);
            self.clamp_scroll();
            cx.notify();
        }
    }

    pub fn turn_page(&mut self, by: isize, cx: &mut Context<Self>) {
        let by = by * self.settings.columns.max(1) as isize;
        let page = self.current_page().saturating_add_signed(by);
        self.show_page(page, cx);
    }

    /// Skips empty pages.
    pub fn show_next_annotated(&mut self, cx: &mut Context<Self>) {
        let pages = self.session.editor.pages().iter().enumerate();
        let mut later = pages.skip(self.current_page() + 1);
        let found = later.find(|(_, page)| page.layers.iter().any(|l| !l.elements.is_empty()));
        match found.map(|(index, _)| index) {
            Some(index) => self.show_page(index, cx),
            None => self.status = crate::language::tr("No later page has content"),
        }
        cx.notify();
    }

    /// Makes sure that a change can be seen.
    pub fn reveal(&mut self, page: Option<PageId>, cx: &mut Context<Self>) {
        let index = page.and_then(|page| self.session.editor.index_of(page));
        if let Some(index) = index {
            let window = Bounds {
                origin: Point::default(),
                size: self.view.canvas.size,
            };
            let visible = self
                .layout()
                .get(index)
                .is_some_and(|page| page.intersects(&window));
            if !visible {
                self.show_page(index, cx);
            }
        }
        cx.notify();
    }

    /// The page at a window position, and the position on that page.
    pub fn locate(&self, position: Point<Pixels>) -> Option<(usize, [f64; 2])> {
        let relative = position - self.view.canvas.origin;
        let page = self
            .layout()
            .iter()
            .position(|bounds| bounds.contains(&relative))?;
        Some((page, self.on_page(page, position)?))
    }

    pub fn on_page(&self, page: usize, position: Point<Pixels>) -> Option<[f64; 2]> {
        let origin = self.view.canvas.origin + self.layout().get(page)?.origin;
        let scale = self.view.scale();
        let map = |to: Pixels, from: Pixels| f64::from((to - from).as_f32() / scale);
        Some([map(position.x, origin.x), map(position.y, origin.y)])
    }

    /// Where a point of a page is in the canvas.
    pub fn in_canvas(&self, page: usize, [x, y]: [f64; 2]) -> Option<Point<Pixels>> {
        let origin = self.layout().get(page)?.origin;
        let scale = self.view.scale();
        Some(origin + point(px(x as f32 * scale), px(y as f32 * scale)))
    }

    // Zoom

    /// Zooms while keeping the point under `anchor` (relative to the canvas) in place.
    pub fn zoom_by(&mut self, factor: f32, anchor: Point<Pixels>, cx: &mut Context<Self>) {
        let view = &mut self.view;
        let zoom = (view.zoom * factor).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        let factor = zoom / view.zoom;
        let center = view.canvas.size.width.as_f32() / 2.0;
        let (x, y) = (anchor.x.as_f32(), anchor.y.as_f32());
        view.scroll.x = px((view.scroll.x.as_f32() - x + center) * factor + x - center);
        view.scroll.y = px((view.scroll.y.as_f32() - y) * factor + y);
        view.zoom = zoom;
        cx.notify();
    }

    pub fn zoom_centered(&mut self, factor: f32, cx: &mut Context<Self>) {
        let size = self.view.canvas.size;
        self.zoom_by(factor, point(size.width / 2.0, size.height / 2.0), cx);
    }

    pub fn zoom_to(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom_centered(zoom / self.view.zoom, cx);
    }

    /// Shows the whole width of the current page, or all of it.
    pub fn fit(&mut self, whole: bool, cx: &mut Context<Self>) {
        let current = self.current_page();
        let columns = self.settings.columns.max(1);
        let pages = self.session.editor.pages();
        let row = pages.chunks(columns).nth(current / columns);
        let row = row.unwrap_or_default();
        let width = row.iter().map(|page| page.width as f32).sum::<f32>();
        let height = row
            .iter()
            .map(|page| page.height as f32)
            .fold(1.0, f32::max);
        let canvas = self.view.canvas.size;
        let gaps = GAP * (row.len() + 1) as f32;
        let mut zoom = (canvas.width.as_f32() - gaps) / width.max(1.0);
        if whole {
            zoom = zoom.min((canvas.height.as_f32() - 2.0 * GAP) / height);
        }
        self.zoom_to((zoom / NATURAL_SIZE).max(*ZOOM_RANGE.start()), cx);
        self.view.scroll.x = px(0.0);
        self.show_page(current, cx);
    }

    fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(40.0));
        if event.modifiers.secondary(cx) {
            let factor = 1.2f32.powf(delta.y.as_f32() / 100.0);
            return self.zoom_by(factor, event.position - self.view.canvas.origin, cx);
        }
        if event.modifiers.shift && delta.x == px(0.0) {
            self.view.scroll.x += delta.y;
        } else {
            self.view.scroll += delta;
        }
        cx.notify();
    }

    pub fn pan(&mut self, offset: Point<Pixels>, cx: &mut Context<Self>) {
        self.view.scroll += offset;
        cx.notify();
    }

    // Input

    fn pointer(&self, position: Point<Pixels>, input: &Input) -> Option<Pointer> {
        let (page, at) = match self.session.captured() {
            Some(page) => (page, self.on_page(page, position)?),
            None => self.locate(position)?,
        };
        Some(self.pointer_at(page, at, input))
    }

    fn pointer_at(&self, page: usize, at: [f64; 2], input: &Input) -> Pointer {
        Pointer {
            page,
            at,
            pressure: input.pressure,
            eraser: input.eraser,
            shift: input.modifiers.shift,
            control: if cfg!(target_os = "macos") {
                input.modifiers.platform
            } else {
                input.modifiers.control
            },
            alt: input.modifiers.alt,
            clicks: input.clicks,
        }
    }

    pub fn begin(
        &mut self,
        position: Point<Pixels>,
        input: Input,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_typing(cx);
        window.focus(&self.focus, cx);
        let tool = self.session.tool();
        if matches!(tool, Tool::Hand | Tool::PdfText) && !input.eraser {
            self.view.panning = (tool == Tool::Hand).then_some(position);
            return self.read_from(position, input.clicks, cx);
        }
        let Some(pointer) = self.pointer(position, &input) else {
            if !self.session.escape() {
                self.view.panning = Some(position);
            }
            return cx.notify();
        };
        if self.session.tool() == Tool::Text && !input.eraser {
            return self.start_typing(pointer.page, pointer.at, window, cx);
        }
        self.session.press(pointer);
        cx.notify();
    }

    pub fn extend(&mut self, position: Point<Pixels>, input: Input, cx: &mut Context<Self>) {
        if let Some(last) = self.view.panning.replace(position) {
            return self.pan(position - last, cx);
        }
        self.view.panning = None;
        if self.read_to(position, cx) {
            return;
        }
        if let Some(pointer) = self.pointer(position, &input) {
            self.session.drag(pointer);
            cx.notify();
        }
    }

    pub fn finish(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        self.view.panning = None;
        self.finish_reading(position, cx);
        if !self.session.is_busy() {
            return;
        }
        let page = self.session.captured();
        let below = position.and_then(|position| self.locate(position));
        let below = below.map(|(page, at)| self.pointer_at(page, at, &Input::default()));
        let overlay = page.map(|page| (page, self.session.overlay(page)));
        self.session.release(below);
        let overlay = overlay.filter(|(_, overlay)| {
            !overlay.strokes.is_empty()
                && !self.session.is_busy()
                && self.session.tool() != Tool::Laser
        });
        self.land(overlay);
        self.animate_laser(cx);
        self.await_handwriting(cx);
        cx.notify();
    }

    fn animate_laser(&mut self, cx: &mut Context<Self>) {
        if !self.session.is_vanishing() {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let frame = std::time::Duration::from_millis(30);
                cx.background_executor().timer(frame).await;
                let step = this.update(cx, |shell, cx| {
                    cx.notify();
                    let pages = shell.session.editor.ids().to_vec();
                    if let Some(page) = pages.first() {
                        shell.session.laser(*page);
                    }
                    shell.session.is_vanishing()
                });
                if !matches!(step, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn hover(&mut self, position: Point<Pixels>, input: Input, cx: &mut Context<Self>) {
        let pointer = self.pointer(position, &input);
        let reads = matches!(self.session.tool(), Tool::Hand | Tool::PdfText);
        let cursor = match (&pointer, self.session.tool()) {
            _ if reads && self.is_link(position, cx) => CursorStyle::PointingHand,
            (_, Tool::Hand) => CursorStyle::OpenHand,
            (None, _) => CursorStyle::Arrow,
            (Some(_), Tool::Text | Tool::PdfText) => CursorStyle::IBeam,
            (Some(pointer), tool) if tool.selects() => {
                match self.session.handle_at(pointer.page, pointer.at) {
                    Some(Handle::Inside) => CursorStyle::ClosedHand,
                    Some(Handle::Rotate) => CursorStyle::PointingHand,
                    Some(Handle::Border(0, _)) => CursorStyle::ResizeUpDown,
                    Some(Handle::Border(_, 0)) => CursorStyle::ResizeLeftRight,
                    Some(Handle::Border(x, y)) if x == y => CursorStyle::ResizeUpLeftDownRight,
                    Some(Handle::Border(..)) => CursorStyle::ResizeUpRightDownLeft,
                    None => CursorStyle::Crosshair,
                }
            }
            _ => CursorStyle::Crosshair,
        };
        if cursor != self.cursor {
            self.cursor = cursor;
            cx.notify();
        }
        let shown = |shell: &Self, page: usize| shell.session.overlay(page).snap;
        if let Some(pointer) = pointer {
            let before = shown(self, pointer.page);
            self.session.hover(pointer);
            if self.session.is_busy() || shown(self, pointer.page) != before {
                cx.notify();
            }
        }
    }

    // Painting

    /// Keeps showing what was finished until the tiles are up to date.
    fn land(&mut self, finished: Option<(usize, Overlay)>) {
        if let Some(sprite) = self.view.sprite.take() {
            self.view.drawing_sprite = None;
            // The transformation was reset, so the last place is the final one.
            if let Some(bounds) = self.view.last_place.take() {
                self.view.landing.push(Landing {
                    page: sprite.page,
                    strokes: vec![],
                    sprite: Some((bounds, sprite.image)),
                });
            }
        } else if let Some((index, overlay)) = finished
            && let Some(page) = self.session.editor.ids().get(index)
        {
            self.view.landing.push(Landing {
                page: *page,
                strokes: overlay.strokes,
                sprite: None,
            });
        }
    }

    /// Requests an image of the selection if there is none that fits.
    fn update_sprite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chosen) = self.session.floating() else {
            return;
        };
        let transform = chosen.transform;
        let fits = |sprite: &Sprite| sprite.transform.has_shape_of(&transform);
        if self.view.sprite.as_ref().is_some_and(fits) || self.view.drawing_sprite.is_some() {
            return;
        }
        let page = chosen.selection.page;
        let elements = chosen.selection.elements.clone();
        let mut bounds = transform.rect(&chosen.frame);
        for (side, sign) in [
            (&mut bounds.left, -1.0),
            (&mut bounds.top, -1.0),
            (&mut bounds.right, 1.0),
            (&mut bounds.bottom, 1.0),
        ] {
            *side += sign * 2.0;
        }
        let largest = (bounds.right - bounds.left).max(bounds.bottom - bounds.top);
        let scale = f64::from(self.view.scale() * self.view.factor);
        let scale = scale.min(MAX_SPRITE / largest.max(1.0)) as f32;
        let result = self.artist.draw(move |renderer| {
            let offset = Transform::moved([-bounds.left, -bounds.top]);
            let elements: Vec<_> = elements
                .iter()
                .map(|e| Arc::new(vertex_edit::transformed(e, transform.then(offset))))
                .collect();
            let size = [bounds.right - bounds.left, bounds.bottom - bounds.top];
            to_sprite(renderer.elements(&elements, size, scale)?)
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let image = result.recv().await.ok().flatten();
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.view.drawing_sprite = None;
                let sprite = image.map(|image| Sprite {
                    page,
                    transform,
                    bounds,
                    image,
                });
                if let Some(sprite) = sprite
                    && let Some(old) = shell.view.sprite.replace(sprite)
                {
                    cx.drop_image(old.image, Some(window));
                }
                cx.notify();
            });
        });
        self.view.drawing_sprite = Some(task);
    }

    /// Requests drawings of the visible pages, and collects those that are ready.
    fn prepare(
        &mut self,
        canvas: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<PaintedPage> {
        self.view.canvas = canvas;
        self.view.factor = window.scale_factor();
        if let Some(whole) = self.view.fit.take() {
            self.fit(whole, cx);
        }
        self.clamp_scroll();
        let factor = self.view.factor;
        let unit = self.view.scale();
        self.session.grab = vertex_edit::GRAB / f64::from(unit);
        #[cfg(windows)]
        if let Some(pen) = &self.pen {
            let edges = [canvas.left(), canvas.top(), canvas.right(), canvas.bottom()];
            pen.set_area(edges.map(|edge| edge.as_f32() * factor));
            pen.set_touch(self.settings.touch != crate::settings::Touch::Ignore);
        }
        let layout = self.layout();
        let pixels = |length: Pixels| length.as_f32() * factor;
        let views: Vec<_> = layout
            .iter()
            .map(|bounds| View {
                left: -pixels(bounds.origin.x),
                top: -pixels(bounds.origin.y),
                width: pixels(canvas.size.width),
                height: pixels(canvas.size.height),
            })
            .collect();
        self.update_sprite(window, cx);
        // The originals stay until there is something to show instead.
        let hidden = self.session.hidden();
        let hidden =
            hidden.filter(|_| self.session.floating().is_none() || self.view.sprite.is_some());
        self.tiles.hide(hidden);
        let events = self.session.editor.take_events();
        events
            .into_iter()
            .for_each(|event| self.tiles.update(event));
        self.tiles
            .prepare(&self.session.editor, unit * factor, &views);
        for image in self.tiles.take_unused() {
            cx.drop_image(image, Some(window));
        }
        let tiles = &self.tiles;
        let landed = |landing: &mut Landing| tiles.is_current(landing.page);
        for landed in self.view.landing.extract_if(.., landed) {
            if let Some((_, image)) = landed.sprite {
                cx.drop_image(image, Some(window));
            }
        }

        let view = Bounds {
            origin: Point::default(),
            size: canvas.size,
        };
        let visible: Vec<_> = layout
            .into_iter()
            .enumerate()
            .filter(|(_, bounds)| bounds.intersects(&view))
            .collect();
        let painted = visible.into_iter().map(|(index, bounds)| {
            self.painted_page(index, canvas.origin + bounds.origin, bounds.size)
        });
        painted.collect()
    }

    fn painted_page(
        &mut self,
        index: usize,
        origin: Point<Pixels>,
        extent: Size<Pixels>,
    ) -> PaintedPage {
        let unit = self.view.scale();
        let id = self.session.editor.ids()[index];
        let place = |rect: &Rect| {
            let at = |x: f64, y: f64| origin + point(px(x as f32 * unit), px(y as f32 * unit));
            Bounds::from_corners(at(rect.left, rect.top), at(rect.right, rect.bottom))
        };
        let images = self.tiles.images(id).into_iter().map(|painted| {
            let area = painted.area;
            let length = |pixels: u32| px(pixels as f32 / painted.scale * unit);
            let bounds = Bounds {
                origin: origin + point(length(area.left), length(area.top)),
                size: size(length(area.width), length(area.height)),
            };
            (bounds, painted.image)
        });
        let mut images: Vec<_> = images.collect();
        let mut ink = vec![];
        let write = |stroke: &Ink, alpha: f32| {
            let mut color = ink_color(stroke);
            color.a *= alpha;
            let mut paths = vec![(draft_paths(stroke, origin, unit), color)];
            if let Some(fill) = stroke.fill {
                let color = Rgba {
                    a: alpha * f32::from(fill) / 255.0,
                    ..color
                };
                paths.insert(0, (fill_path(&stroke.points, origin, unit), color));
            }
            paths
        };
        for landing in self.view.landing.iter().filter(|l| l.page == id) {
            images.extend(landing.sprite.clone());
            ink.extend(landing.strokes.iter().flat_map(|stroke| write(stroke, 1.0)));
        }
        if let (Some(sprite), Some(chosen)) = (&self.view.sprite, self.session.floating())
            && sprite.page == id
        {
            let bounds = sprite.transform.carry(&chosen.transform, &sprite.bounds);
            let bounds = place(&bounds);
            self.view.last_place = Some(bounds);
            images.push((bounds, sprite.image.clone()));
        }
        for (stroke, visible) in self.session.laser(id) {
            ink.extend(write(&stroke, visible));
        }
        for (area, color) in self.read_areas(id) {
            let Rect {
                left,
                top,
                right,
                bottom,
            } = area;
            let corners = [[left, top], [right, top], [right, bottom], [left, bottom]];
            ink.push((fill_path(&corners, origin, unit), color));
        }
        let overlay = self.session.overlay(index);
        ink.extend(overlay.strokes.iter().flat_map(|stroke| write(stroke, 1.0)));
        ink.extend(overlay_paths(&overlay, origin, unit));
        let paper = match self.session.editor.pages()[index].background {
            Background::Solid { color, .. } => color,
            _ => Color::WHITE,
        };
        PaintedPage {
            bounds: Bounds {
                origin,
                size: extent,
            },
            paper: opaque(paper),
            images,
            ink,
        }
    }

    pub fn canvas(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let shell = cx.entity();
        let pages = canvas(
            move |bounds, window, cx| {
                shell.update(cx, |shell, cx| shell.prepare(bounds, window, cx))
            },
            |bounds, pages, window, _| paint(pages, bounds, window),
        );
        div()
            .id("pages")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .cursor(self.cursor)
            .child(pages.size_full())
            .on_scroll(cx.listener(Self::wheel))
            .on_pinch(cx.listener(|shell, event: &PinchEvent, _, cx| {
                let anchor = event.position - shell.view.canvas.origin;
                shell.zoom_by(1.0 + event.delta, anchor, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, event: &MouseDownEvent, window, cx| {
                    let input = shell.input_now(event.modifiers, event.click_count);
                    shell.begin(event.position, input, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|shell, event: &MouseDownEvent, _, _| {
                    shell.view.panning = Some(event.position);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|shell, event: &MouseDownEvent, _, cx| {
                    shell.select_for_menu(event.position, cx);
                }),
            )
            .on_mouse_move(cx.listener(|shell, event: &MouseMoveEvent, _, cx| {
                let input = shell.input_now(event.modifiers, 0);
                match event.pressed_button {
                    Some(MouseButton::Left | MouseButton::Middle) => {
                        shell.extend(event.position, input, cx);
                    }
                    None => shell.hover(event.position, input, cx),
                    _ => {}
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|shell, event: &MouseUpEvent, _, cx| {
                    shell.finish(Some(event.position), cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| shell.finish(None, cx)),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|shell, _, _, _| shell.view.panning = None),
            )
            .on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(|shell, _, _, _| shell.view.panning = None),
            )
    }

    /// What GPUI says about the mouse, and what else is known if it is a pen.
    fn input_now(&self, modifiers: Modifiers, clicks: usize) -> Input {
        #[cfg(windows)]
        let (pressure, eraser) = (None, false);
        #[cfg(not(windows))]
        let (pressure, eraser) = self
            .stylus
            .as_ref()
            .map_or((None, false), crate::stylus::Stylus::read);
        Input {
            pressure,
            eraser,
            modifiers,
            clicks,
        }
    }

    /// A click with the right button selects what is there, so that the menu refers to it.
    fn select_for_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(pointer) = self.pointer(position, &Input::default()) else {
            return;
        };
        if self.session.is_busy()
            || !self.session.tool().selects()
            || self.session.handle_at(pointer.page, pointer.at).is_some()
        {
            return;
        }
        self.session.press(pointer);
        self.session.release(Some(pointer));
        cx.notify();
    }
}

/// What is known about the pointer besides its position.
#[derive(Clone, Copy, Default)]
pub struct Input {
    pub pressure: Option<f64>,
    pub eraser: bool,
    pub modifiers: Modifiers,
    pub clicks: usize,
}

pub fn opaque(Color { r, g, b }: Color) -> Rgba {
    let channel = |value: u8| f32::from(value) / 255.0;
    Rgba {
        r: channel(r),
        g: channel(g),
        b: channel(b),
        a: 1.0,
    }
}

fn ink_color(stroke: &Ink) -> Rgba {
    let a = if stroke.tool == InkTool::Highlighter {
        0.47
    } else {
        1.0
    };
    Rgba {
        a,
        ..opaque(stroke.color)
    }
}

fn mapper(origin: Point<Pixels>, scale: f32) -> impl Fn(&[f64; 2]) -> Point<Pixels> {
    move |p| origin + point(px(p[0] as f32 * scale), px(p[1] as f32 * scale))
}

fn line(points: &[Point<Pixels>], width: f32, dashes: &[Pixels]) -> Option<gpui::Path> {
    let options = StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..StrokeOptions::default()
    };
    let mut path = PathBuilder::default().with_style(PathStyle::Stroke(options));
    if !dashes.is_empty() {
        path = path.dash_array(dashes);
    }
    path.move_to(*points.first()?);
    points[1..].iter().for_each(|p| path.line_to(*p));
    path.build().ok()
}

/// Segments of equal width share a path, so that transparent strokes do not overlap themselves.
fn draft_paths(stroke: &Ink, origin: Point<Pixels>, scale: f32) -> Vec<gpui::Path> {
    let points: Vec<_> = stroke.points.iter().map(mapper(origin, scale)).collect();
    if points.len() < 2 {
        return vec![];
    }
    if stroke.widths.is_empty() {
        let dashes = stroke
            .dashes
            .iter()
            .map(|length| px(*length as f32 * scale));
        let dashes: Vec<_> = dashes.collect();
        let path = line(&points, stroke.width as f32 * scale, &dashes);
        return path.into_iter().collect();
    }
    let segments = points.windows(2).zip(&stroke.widths);
    segments
        .filter_map(|(pair, width)| line(pair, *width as f32 * scale, &[]))
        .collect()
}

fn fill_path(points: &[[f64; 2]], origin: Point<Pixels>, scale: f32) -> Vec<gpui::Path> {
    let points: Vec<_> = points.iter().map(mapper(origin, scale)).collect();
    if points.len() < 3 {
        return vec![];
    }
    let mut path = PathBuilder::fill();
    path.add_polygon(&points, true);
    path.build().ok().into_iter().collect()
}

fn dot(center: Point<Pixels>, radius: f32) -> Option<gpui::Path> {
    // A line without length, but with round ends.
    let end = center + point(px(0.01), px(0.0));
    line(&[center, end], 2.0 * radius, &[])
}

fn overlay_paths(
    overlay: &Overlay,
    origin: Point<Pixels>,
    scale: f32,
) -> Vec<(Vec<gpui::Path>, Rgba)> {
    let map = mapper(origin, scale);
    let mapped = |points: &[[f64; 2]]| points.iter().map(&map).collect::<Vec<_>>();
    let mut paths = vec![];
    for outline in &overlay.outlines {
        let path = line(&mapped(outline), 1.5, &[px(5.0), px(4.0)]);
        paths.push((path.into_iter().collect(), rgb(ACCENT)));
    }
    for part in &overlay.highlighted {
        let path = match &mapped(part)[..] {
            [point] => dot(*point, 6.0),
            points => line(points, 4.0, &[]),
        };
        paths.push((path.into_iter().collect(), rgb(HIGHLIGHT)));
    }
    for (points, inner, outer) in [(&overlay.vertices, 2.0, 3.5), (&overlay.handles, 3.5, 5.0)] {
        let dots = |radius: f32| -> Vec<_> {
            let points = mapped(points).into_iter();
            points.filter_map(|p| dot(p, radius)).collect()
        };
        paths.push((dots(outer), rgb(ACCENT)));
        paths.push((dots(inner), rgb(0xffffff)));
    }
    if let Some(target) = &overlay.snap {
        let center = map(&[target.point.x, target.point.y]);
        let at = |x: f32, y: f32| center + point(px(x), px(y));
        let lines = match target.kind {
            SnapKind::Vertex => vec![vec![
                at(-6.0, -6.0),
                at(6.0, -6.0),
                at(6.0, 6.0),
                at(-6.0, 6.0),
                at(-6.0, -6.0),
            ]],
            SnapKind::Midpoint => {
                vec![vec![
                    at(0.0, -7.0),
                    at(7.0, 5.0),
                    at(-7.0, 5.0),
                    at(0.0, -7.0),
                ]]
            }
            SnapKind::Intersection => vec![
                vec![at(-6.0, -6.0), at(6.0, 6.0)],
                vec![at(-6.0, 6.0), at(6.0, -6.0)],
            ],
            SnapKind::OnEdge => {
                let angles = (0..=16).map(|i| f32::to_radians(22.5 * i as f32).sin_cos());
                vec![angles.map(|(sin, cos)| at(6.0 * cos, 6.0 * sin)).collect()]
            }
            SnapKind::Grid => vec![
                vec![at(-4.0, 0.0), at(4.0, 0.0)],
                vec![at(0.0, -4.0), at(0.0, 4.0)],
            ],
        };
        let lines = lines.iter().filter_map(|points| line(points, 2.0, &[]));
        paths.push((lines.collect(), rgb(HIGHLIGHT)));
    }
    paths
}

fn paint(pages: Vec<PaintedPage>, canvas: Bounds<Pixels>, window: &mut Window) {
    window.with_content_mask(Some(ContentMask { bounds: canvas }), |window| {
        for page in pages {
            window.paint_quad(fill(page.bounds, page.paper));
            for (bounds, image) in page.images {
                let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
            }
            for (paths, color) in page.ink {
                paths
                    .into_iter()
                    .for_each(|path| window.paint_path(path, color));
            }
        }
    });
}
