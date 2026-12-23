// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod editor;
mod pen;
mod tiles;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use editor::{Draft, Editor};
use gpui::*;
use tiles::{Tiles, View};
use vertex_xopp::{Background, Color, Element, Stroke as Ink, Tool};

actions!(
    vertex_note,
    [Open, Save, SaveAs, Undo, Redo, ZoomIn, ZoomOut, Quit]
);

/// The main modifier key of the platform, plus `$key`.
macro_rules! shortcut {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

const PAGE_GAP: f32 = 16.0;
const ZOOM_STEP: f32 = 1.2;
const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.2..=5.0;
/// Page units (1/72 inch) to logical pixels (1/96 inch).
const NATURAL_SIZE: f32 = 96.0 / 72.0;
const PEN_WIDTH: f64 = 1.41;
const HIGHLIGHTER_WIDTH: f64 = 8.5;
const ERASER_RADIUS: f64 = 4.0;
const COLORS: [u32; 5] = [0x000000, 0x3333cc, 0xff0000, 0x008000, 0xff8000];

struct Shell {
    focus: FocusHandle,
    editor: Editor,
    tiles: Tiles,
    /// Passes finished drawings on to `tiles`.
    _drawings: Task<()>,
    draft: Option<Draft>,
    erasing: bool,
    tool: Tool,
    color: Color,
    zoom: f32,
    /// Physical pixels per logical one.
    factor: f32,
    scroll: Point<Pixels>,
    /// Where the pages were drawn last, in window coordinates.
    canvas: Bounds<Pixels>,
    status: SharedString,
    #[cfg(windows)]
    pen: Option<pen::Pen>,
}

impl Shell {
    fn new(file: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = Editor::new();
        let (tiles, drawings) = Self::start_drawing(&editor, window, cx);
        let mut shell = Self {
            focus: cx.focus_handle(),
            tiles,
            _drawings: drawings,
            editor,
            draft: None,
            erasing: false,
            tool: Tool::Pen,
            color: Color::hex(COLORS[0]),
            zoom: 1.0,
            factor: window.scale_factor(),
            scroll: Point::default(),
            canvas: Bounds::default(),
            status: "".into(),
            #[cfg(windows)]
            pen: None,
        };
        window.focus(&shell.focus, cx);
        #[cfg(windows)]
        {
            let (sender, samples) = async_channel::unbounded();
            shell.pen = pen::Pen::attach(window, sender);
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(sample) = samples.recv().await {
                    if this
                        .update_in(cx, |shell, window, cx| shell.pen_sample(sample, window, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let close = |shell: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                if shell.editor.is_modified() {
                    shell.discard_then(window, cx, |_, window, _| window.remove_window());
                    return false;
                }
                true
            };
            this.update(cx, |shell, cx| close(shell, window, cx))
                .unwrap_or(true)
        });
        if let Some(file) = file {
            shell.load(&file, window, cx);
        }
        shell
    }

    fn start_drawing(
        editor: &Editor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Tiles, Task<()>) {
        let (tiles, results) = Tiles::new(&editor.document);
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Ok(drawn) = results.recv().await {
                let insert = |shell: &mut Self, cx: &mut Context<Self>| {
                    shell.tiles.insert(drawn);
                    cx.notify();
                };
                if this.update(cx, insert).is_err() {
                    break;
                }
            }
        });
        (tiles, task)
    }

    // Files

    fn load(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        match Editor::open(path) {
            Ok((editor, warnings)) => {
                for image in self.tiles.take_all() {
                    cx.drop_image(image, Some(window));
                }
                (self.tiles, self._drawings) = Self::start_drawing(&editor, window, cx);
                self.editor = editor;
                self.draft = None;
                self.scroll = Point::default();
                self.status = "".into();
                if !warnings.is_empty() {
                    let message = "Some of this document could not be read";
                    drop(window.prompt(
                        PromptLevel::Warning,
                        message,
                        Some(&warnings.join("\n")),
                        &["OK"],
                        cx,
                    ));
                }
            }
            Err(error) => self.status = format!("Cannot open {}: {error}", path.display()).into(),
        }
        cx.notify();
    }

    fn discard_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if !self.editor.is_modified() {
            return then(self, window, cx);
        }
        let message = "This document has unsaved changes";
        let answer = window.prompt(
            PromptLevel::Warning,
            message,
            None,
            &["Discard changes", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, then);
            }
        })
        .detach();
    }

    fn open(&mut self, _: &Open, window: &mut Window, cx: &mut Context<Self>) {
        self.discard_then(window, cx, |_, window, cx| {
            let options = PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            };
            let choice = cx.prompt_for_paths(options);
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Ok(Some(paths))) = choice.await
                    && let Some(path) = paths.first()
                {
                    let _ = this.update_in(cx, |shell, window, cx| shell.load(path, window, cx));
                }
            })
            .detach();
        });
    }

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        match self.editor.path().map(Path::to_owned) {
            Some(path) => self.write(&path, cx),
            None => self.save_as(&SaveAs, window, cx),
        }
    }

    fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self
            .editor
            .path()
            .and_then(Path::parent)
            .map(Path::to_owned);
        let directory = directory.or_else(std::env::home_dir).unwrap_or_default();
        let choice = cx.prompt_for_new_path(&directory, Some("note.xopp"));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut path))) = choice.await {
                if path.extension().is_none_or(|extension| extension != "xopp") {
                    path.as_mut_os_string().push(".xopp");
                }
                let _ = this.update(cx, |shell, cx| shell.write(&path, cx));
            }
        })
        .detach();
    }

    fn write(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.status = match self.editor.save(path) {
            Ok(()) => format!("Saved {}", path.display()).into(),
            Err(error) => format!("Cannot save {}: {error}", path.display()).into(),
        };
        cx.notify();
    }

    // Pages

    fn page_scale(&self) -> f32 {
        self.zoom * NATURAL_SIZE
    }

    /// Position of every page relative to the top left corner of the canvas. Starts at physical pixels, as the
    /// drawings of the pages would get blurry otherwise.
    fn layout(&self) -> Vec<Bounds<Pixels>> {
        let scale = self.page_scale();
        let mut top = PAGE_GAP;
        let pages = &self.editor.document.pages;
        let place = pages.iter().map(|page| {
            let (width, height) = (page.width as f32 * scale, page.height as f32 * scale);
            let left = (self.canvas.size.width.as_f32() - width) / 2.0;
            let snap = |position: f32| px((position * self.factor).round() / self.factor);
            let origin = point(
                snap(left + self.scroll.x.as_f32()),
                snap(top + self.scroll.y.as_f32()),
            );
            top += height + PAGE_GAP;
            Bounds {
                origin,
                size: size(px(width), px(height)),
            }
        });
        place.collect()
    }

    fn clamp_scroll(&mut self) {
        let layout = self.layout();
        let Some(last) = layout.last() else {
            return;
        };
        let height = (last.bottom() - self.scroll.y).as_f32() + PAGE_GAP;
        let widest = layout
            .iter()
            .map(|page| page.size.width.as_f32())
            .fold(0.0, f32::max)
            + 2.0 * PAGE_GAP;
        let spare = ((widest - self.canvas.size.width.as_f32()) / 2.0).max(0.0);
        let lowest = (self.canvas.size.height.as_f32() - height).min(0.0);
        self.scroll.x = px(self.scroll.x.as_f32().clamp(-spare, spare));
        self.scroll.y = px(self.scroll.y.as_f32().clamp(lowest, 0.0));
    }

    /// The page at a window position, and the position on that page.
    fn locate(&self, position: Point<Pixels>) -> Option<(usize, [f64; 2])> {
        let relative = position - self.canvas.origin;
        let page = self
            .layout()
            .iter()
            .position(|bounds| bounds.contains(&relative))?;
        Some((page, self.on_page(page, position)?))
    }

    fn on_page(&self, page: usize, position: Point<Pixels>) -> Option<[f64; 2]> {
        let origin = self.canvas.origin + self.layout().get(page)?.origin;
        let scale = self.page_scale();
        let map = |to: Pixels, from: Pixels| f64::from((to - from).as_f32() / scale);
        Some([map(position.x, origin.x), map(position.y, origin.y)])
    }

    /// Requests drawings of the visible pages, and collects those that are ready.
    fn prepare(
        &mut self,
        canvas: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<PaintedPage> {
        self.canvas = canvas;
        self.factor = window.scale_factor();
        self.clamp_scroll();
        let factor = self.factor;
        #[cfg(windows)]
        if let Some(pen) = &self.pen {
            let edges = [canvas.left(), canvas.top(), canvas.right(), canvas.bottom()];
            pen.set_area(edges.map(|edge| edge.as_f32() * factor));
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
        let scale = self.page_scale() * factor;
        self.tiles.prepare(&self.editor.document, scale, &views);
        for image in self.tiles.take_unused() {
            cx.drop_image(image, Some(window));
        }

        let view = Bounds {
            origin: Point::default(),
            size: canvas.size,
        };
        let visible = layout.into_iter().enumerate();
        let visible = visible.filter(|(_, bounds)| bounds.intersects(&view));
        let painted = visible.map(|(index, bounds)| {
            let origin = canvas.origin + bounds.origin;
            let images = self.tiles.images(index).into_iter().map(|painted| {
                let area = painted.area;
                let length = |pixels: u32| px(pixels as f32 / painted.scale * self.page_scale());
                let bounds = Bounds {
                    origin: origin + point(length(area.left), length(area.top)),
                    size: size(length(area.width), length(area.height)),
                };
                (bounds, painted.image)
            });
            let draft = self.draft.as_ref().filter(|draft| draft.page == index);
            let ink = draft.map(|draft| {
                (
                    draft_paths(&draft.stroke, origin, self.page_scale()),
                    ink_color(&draft.stroke),
                )
            });
            let paper = match self.editor.document.pages[index].background {
                Background::Solid { color, .. } => color,
                _ => Color::WHITE,
            };
            PaintedPage {
                bounds: Bounds { origin, ..bounds },
                paper: opaque(paper),
                images: images.collect(),
                ink,
            }
        });
        painted.collect()
    }

    // Tools

    fn begin(
        &mut self,
        position: Point<Pixels>,
        pressure: Option<f64>,
        eraser: bool,
        cx: &mut Context<Self>,
    ) {
        self.finish(cx);
        self.erasing = eraser || self.tool == Tool::Eraser;
        if self.erasing {
            return self.erase(position, cx);
        }
        if let Some((page, point)) = self.locate(position) {
            let width = if self.tool == Tool::Highlighter {
                HIGHLIGHTER_WIDTH
            } else {
                PEN_WIDTH
            };
            self.draft = Some(Draft::new(
                page, self.tool, self.color, width, point, pressure,
            ));
            cx.notify();
        }
    }

    fn extend(&mut self, position: Point<Pixels>, pressure: Option<f64>, cx: &mut Context<Self>) {
        if self.erasing {
            return self.erase(position, cx);
        }
        let Some(page) = self.draft.as_ref().map(|draft| draft.page) else {
            return;
        };
        if let (Some(point), Some(draft)) = (self.on_page(page, position), &mut self.draft) {
            draft.push(point, pressure);
            cx.notify();
        }
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.erasing = false;
        let Some(draft) = self.draft.take() else {
            return;
        };
        let (page, stroke) = draft.finish();
        let element = Arc::new(Element::Stroke(stroke));
        self.tiles.added(page, element.clone());
        self.editor.add(page, element);
        cx.notify();
    }

    fn erase(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((page, point)) = self.locate(position) else {
            return;
        };
        while let Some(stroke) = self.editor.stroke_at(page, point, ERASER_RADIUS) {
            let removed = self.editor.remove(stroke);
            self.tiles
                .changed(page, vertex_render::bounds(&removed).ok());
            cx.notify();
        }
    }

    #[cfg(windows)]
    fn pen_sample(&mut self, sample: pen::Sample, window: &mut Window, cx: &mut Context<Self>) {
        let factor = window.scale_factor();
        let position = point(
            px(sample.position[0] / factor),
            px(sample.position[1] / factor),
        );
        match sample.phase {
            pen::Phase::Down => self.begin(position, sample.pressure, sample.eraser, cx),
            pen::Phase::Move => self.extend(position, sample.pressure, cx),
            pen::Phase::Up => self.finish(cx),
        }
    }

    fn step_history(&mut self, change: Option<(usize, Arc<Element>)>, cx: &mut Context<Self>) {
        if let Some((page, element)) = change {
            self.tiles
                .changed(page, vertex_render::bounds(&element).ok());
            cx.notify();
        }
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.finish(cx);
        let change = self.editor.undo();
        self.step_history(change, cx);
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.finish(cx);
        let change = self.editor.redo();
        self.step_history(change, cx);
    }

    /// Zooms while keeping the point under `anchor` (relative to the canvas) in place.
    fn zoom_by(&mut self, factor: f32, anchor: Point<Pixels>, cx: &mut Context<Self>) {
        let zoom = (self.zoom * factor).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        let factor = zoom / self.zoom;
        let center = self.canvas.size.width.as_f32() / 2.0;
        self.scroll.x = px(
            (self.scroll.x.as_f32() - anchor.x.as_f32() + center) * factor + anchor.x.as_f32()
                - center,
        );
        self.scroll.y =
            px((self.scroll.y.as_f32() - anchor.y.as_f32()) * factor + anchor.y.as_f32());
        self.zoom = zoom;
        cx.notify();
    }

    fn zoom_centered(&mut self, factor: f32, cx: &mut Context<Self>) {
        let anchor = point(self.canvas.size.width / 2.0, self.canvas.size.height / 2.0);
        self.zoom_by(factor, anchor, cx);
    }

    fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(40.0));
        if event.modifiers.secondary(cx) {
            let factor = ZOOM_STEP.powf(delta.y.as_f32() / 100.0);
            return self.zoom_by(factor, event.position - self.canvas.origin, cx);
        }
        self.scroll += delta;
        cx.notify();
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |label: &'static str, active: bool| {
            let background = rgb(if active { 0x3b5bdb } else { 0x343a40 });
            div()
                .id(label)
                .px_3()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .bg(background)
                .child(label)
        };
        let tools = [
            ("Pen", Tool::Pen),
            ("Highlighter", Tool::Highlighter),
            ("Eraser", Tool::Eraser),
        ];
        let tools = tools.map(|(label, tool)| {
            button(label, self.tool == tool).on_click(cx.listener(move |shell, _, _, cx| {
                shell.tool = tool;
                cx.notify();
            }))
        });
        let colors = COLORS.map(|value| {
            let active = self.color == Color::hex(value);
            let border = rgb(if active { 0xffffff } else { 0x495057 });
            let swatch = div()
                .id(("color", value as usize))
                .size_6()
                .rounded_full()
                .cursor_pointer();
            swatch
                .bg(rgb(value))
                .border_2()
                .border_color(border)
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.color = Color::hex(value);
                    cx.notify();
                }))
        });
        div()
            .flex()
            .items_center()
            .gap_2()
            .p_2()
            .bg(rgb(0x212529))
            .child(
                button("Open", false)
                    .on_click(cx.listener(|shell, _, window, cx| shell.open(&Open, window, cx))),
            )
            .child(
                button("Save", false)
                    .on_click(cx.listener(|shell, _, window, cx| shell.save(&Save, window, cx))),
            )
            .child(
                button("Undo", false)
                    .on_click(cx.listener(|shell, _, window, cx| shell.undo(&Undo, window, cx))),
            )
            .child(
                button("Redo", false)
                    .on_click(cx.listener(|shell, _, window, cx| shell.redo(&Redo, window, cx))),
            )
            .children(tools)
            .children(colors)
    }

    fn status_line(&self) -> String {
        let name = self
            .editor
            .path()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned());
        format!(
            "{}{} · {} pages · {:.0}%  {}",
            name.as_deref().unwrap_or("Untitled"),
            if self.editor.is_modified() {
                " (modified)"
            } else {
                ""
            },
            self.editor.document.pages.len(),
            self.zoom * 100.0,
            self.status,
        )
    }
}

struct PaintedPage {
    bounds: Bounds<Pixels>,
    /// Shown where nothing is drawn yet.
    paper: Rgba,
    images: Vec<(Bounds<Pixels>, Arc<RenderImage>)>,
    ink: Option<(Vec<gpui::Path>, Rgba)>,
}

fn opaque(Color { r, g, b }: Color) -> Rgba {
    let channel = |value: u8| f32::from(value) / 255.0;
    Rgba {
        r: channel(r),
        g: channel(g),
        b: channel(b),
        a: 1.0,
    }
}

fn ink_color(stroke: &Ink) -> Rgba {
    let a = if stroke.tool == Tool::Highlighter {
        0.47
    } else {
        1.0
    };
    Rgba {
        a,
        ..opaque(stroke.color)
    }
}

/// Segments of equal width share a path, so that transparent strokes do not overlap themselves.
fn draft_paths(stroke: &Ink, origin: Point<Pixels>, scale: f32) -> Vec<gpui::Path> {
    let position = |p: &[f64; 2]| origin + point(px(p[0] as f32 * scale), px(p[1] as f32 * scale));
    let build = |points: &[[f64; 2]], width: f64| {
        let options = StrokeOptions {
            line_width: width as f32 * scale,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..StrokeOptions::default()
        };
        let mut path = PathBuilder::default().with_style(PathStyle::Stroke(options));
        path.move_to(position(points.first()?));
        points[1..].iter().for_each(|p| path.line_to(position(p)));
        path.build().ok()
    };
    if stroke.points.len() < 2 {
        return vec![];
    }
    if stroke.widths.is_empty() {
        return build(&stroke.points, stroke.width).into_iter().collect();
    }
    stroke
        .points
        .windows(2)
        .zip(&stroke.widths)
        .filter_map(|(pair, width)| build(pair, *width))
        .collect()
}

fn paint(pages: Vec<PaintedPage>, canvas: Bounds<Pixels>, window: &mut Window) {
    window.with_content_mask(Some(ContentMask { bounds: canvas }), |window| {
        for page in pages {
            window.paint_quad(fill(page.bounds, page.paper));
            for (bounds, image) in page.images {
                let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
            }
            if let Some((paths, color)) = page.ink {
                paths
                    .into_iter()
                    .for_each(|path| window.paint_path(path, color));
            }
        }
    });
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shell = cx.entity();
        let pages = canvas(
            move |bounds, window, cx| {
                shell.update(cx, |shell, cx| shell.prepare(bounds, window, cx))
            },
            |bounds, pages, window, _| paint(pages, bounds, window),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x495057))
            .text_color(rgb(0xf8f9fa))
            .text_sm()
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(|shell, _: &ZoomIn, _, cx| shell.zoom_centered(ZOOM_STEP, cx)))
            .on_action(
                cx.listener(|shell, _: &ZoomOut, _, cx| shell.zoom_centered(1.0 / ZOOM_STEP, cx)),
            )
            .on_action(cx.listener(|shell, _: &Quit, window, cx| {
                shell.discard_then(window, cx, |_, window, _| window.remove_window());
            }))
            .child(self.toolbar(cx))
            .child(
                div()
                    .id("pages")
                    .flex_1()
                    .min_h_0()
                    .child(pages.size_full())
                    .on_scroll(cx.listener(Self::wheel))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|shell, event: &MouseDownEvent, _, cx| {
                            shell.begin(event.position, None, false, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(|shell, event: &MouseMoveEvent, _, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            shell.extend(event.position, None, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|shell, _, _, cx| shell.finish(cx)),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|shell, _, _, cx| shell.finish(cx)),
                    ),
            )
            .child(
                div()
                    .px_3()
                    .py_1()
                    .bg(rgb(0x212529))
                    .child(self.status_line()),
            )
    }
}

fn main() {
    let file = std::env::args_os().nth(1).map(PathBuf::from);
    gpui_platform::application().run(move |cx| {
        cx.bind_keys([
            KeyBinding::new(shortcut!("o"), Open, None),
            KeyBinding::new(shortcut!("s"), Save, None),
            KeyBinding::new(shortcut!("shift-s"), SaveAs, None),
            KeyBinding::new(shortcut!("z"), Undo, None),
            KeyBinding::new(shortcut!("y"), Redo, None),
            KeyBinding::new(shortcut!("shift-z"), Redo, None),
            KeyBinding::new(shortcut!("="), ZoomIn, None),
            KeyBinding::new(shortcut!("-"), ZoomOut, None),
            KeyBinding::new(shortcut!("q"), Quit, None),
        ]);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let titlebar = TitlebarOptions {
            title: Some("VertexNote".into()),
            ..Default::default()
        };
        let options = WindowOptions {
            titlebar: Some(titlebar),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| Shell::new(file, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
