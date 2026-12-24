// SPDX-License-Identifier: AGPL-3.0-or-later
//! The window: what it consists of, and the simple commands.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::*;
use gpui_component::{WindowExt, notification::Notification};
use vertex_edit::{Arrange, Editor, EraserMode, Options, Recovery, Session, Tool};
use vertex_geometry::ConstraintKind;
use vertex_xopp::{Color, Page};

use crate::canvas::Viewport;
use crate::language::{self, tr};
use crate::settings::{self, Settings};
use crate::tiles::{Artist, Tiles};
#[cfg(windows)]
use crate::{canvas::Input, pen, touch};
use crate::{commands, extensions, files, look, panels, reading, sound, typing};

pub struct Shell {
    pub focus: FocusHandle,
    pub session: Session,
    pub settings: Settings,
    pub view: Viewport,
    pub tiles: Tiles,
    /// Passes finished drawings on to `tiles`.
    drawings: Task<()>,
    pub artist: Artist,
    pub panels: panels::Panels,
    pub reading: reading::Reading,
    pub sound: sound::Sound,
    pub extensions: extensions::Extensions,
    /// The formula that LaTeX works on.
    pub translating: Option<Task<()>>,
    pub typing: Option<typing::Field>,
    /// Waits for handwriting that can be read.
    pub reading_ink: Option<Task<()>>,
    pub cursor: CursorStyle,
    pub status: SharedString,
    pub recovery: Option<Recovery>,
    pub writing: files::Writing,
    /// Commands by their shortcuts.
    keys: HashMap<String, String>,
    #[cfg(windows)]
    touches: touch::Touches,
    /// The finger that writes.
    #[cfg(windows)]
    writing_finger: Option<u32>,
    #[cfg(windows)]
    pub pen: Option<pen::Pen>,
    #[cfg(not(windows))]
    pub stylus: Option<crate::stylus::Stylus>,
    _backups: Task<()>,
}

impl Shell {
    pub fn new(
        file: Option<PathBuf>,
        opened: async_channel::Receiver<PathBuf>,
        settings: Settings,
        problem: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = Session::new(Editor::new(), settings.options.clone(), settings.tool);
        let (tiles, drawings) = Self::start_drawing(&session.editor, window, cx);
        let recovery = settings::recovery_directory();
        let abandoned = recovery.as_deref().map(Recovery::abandoned);
        let mut shell = Self {
            focus: cx.focus_handle(),
            session,
            view: Viewport::new(),
            tiles,
            drawings,
            artist: Artist::start(None),
            panels: panels::Panels::new(window, cx),
            reading: reading::Reading::default(),
            sound: sound::Sound::default(),
            extensions: extensions::Extensions::default(),
            translating: None,
            typing: None,
            reading_ink: None,
            cursor: CursorStyle::Crosshair,
            status: "".into(),
            recovery: recovery.and_then(|directory| Recovery::start(&directory).ok()),
            writing: files::Writing::default(),
            keys: HashMap::new(),
            #[cfg(windows)]
            touches: touch::Touches::default(),
            #[cfg(windows)]
            writing_finger: None,
            #[cfg(windows)]
            pen: None,
            #[cfg(not(windows))]
            stylus: crate::stylus::Stylus::attach(window),
            _backups: Self::start_backups(settings.backup_interval, cx),
            settings,
        };
        window.focus(&shell.focus, cx);
        shell.bind_keys();
        #[cfg(windows)]
        {
            let (sender, inputs) = async_channel::unbounded();
            shell.pen = pen::Pen::attach(window, sender);
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(input) = inputs.recv().await {
                    let handle = |shell: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        shell.pen_input(input, window, cx);
                    };
                    if this.update_in(cx, handle).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.observe_window_appearance(window, |shell, window, cx| {
            if shell.settings.theme == settings::Theme::System {
                look::apply_theme(settings::Theme::System, window, cx);
            }
        })
        .detach();
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |shell, cx| shell.may_close(window, cx))
                .unwrap_or(true)
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(path) = opened.recv().await {
                let open = |shell: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    shell.open_path(path, window, cx);
                };
                if this.update_in(cx, open).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Notifications can only be shown once the window has its content.
        cx.defer_in(window, move |shell, window, cx| {
            shell.load_plugins(window, cx);
            if shell.settings.check_updates {
                shell.check_for_updates(true, window, cx);
            }
            if let Some(problem) = problem {
                let message = tr("The settings cannot be read and were reset");
                shell.show_error(format!("{message}\n{problem}"), window, cx);
            }
            if let Some(file) = file {
                shell.load(&file, window, cx);
            }
            if let Some(abandoned) = abandoned.filter(|abandoned| !abandoned.is_empty()) {
                shell.offer_recovery(abandoned, window, cx);
            }
        });
        shell
    }

    fn start_drawing(
        editor: &Editor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Tiles, Task<()>) {
        let (tiles, results) = Tiles::new(editor);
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

    /// Shows another document. Whatever the current one contains is forgotten.
    pub fn replace_document(
        &mut self,
        editor: Editor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.typing = None;
        self.silence();
        self.translating = None;
        let panels = self.panels.take_images();
        let images = self.tiles.take_all().into_iter();
        for image in images.chain(self.view.take_images()).chain(panels) {
            cx.drop_image(image, Some(window));
        }
        (self.tiles, self.drawings) = Self::start_drawing(&editor, window, cx);
        let pdf = editor.document().pdf.as_ref();
        self.artist = Artist::start(pdf.and_then(|pdf| pdf.data.clone()));
        let options = self.session.options.clone();
        self.session = Session::new(editor, options, self.session.tool());
        self.start_reading(cx);
        self.clear_backup();
        self.view = Viewport::new();
        self.status = "".into();
        self.update_title(window);
        cx.notify();
    }

    pub fn update_title(&self, window: &mut Window) {
        window.set_window_title(&format!("{} - VertexNote", self.name()));
    }

    pub fn notify_user(
        &mut self,
        notification: Notification,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.push_notification(notification, cx);
    }

    pub fn show_error(
        &mut self,
        message: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let error = Notification::error(message).autohide(false);
        self.notify_user(error, window, cx);
    }

    // Settings

    /// Keeps the options that are changed by using the application.
    pub fn save_settings(&mut self) {
        self.settings.options = self.session.options.clone();
        self.settings.tool = self.session.tool();
        if let Err(error) = self.settings.save() {
            self.status = error.to_string().into();
        }
    }

    pub fn use_theme(
        &mut self,
        theme: settings::Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.theme = theme;
        look::apply_theme(theme, window, cx);
        self.save_settings();
        window.refresh();
    }

    pub fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        language::select(self.settings.language.as_deref());
        look::apply_theme(self.settings.theme, window, cx);
        self._backups = Self::start_backups(self.settings.backup_interval, cx);
        self.bind_keys();
        self.save_settings();
        window.refresh();
    }

    pub fn bind_keys(&mut self) {
        let plugins = self.plugin_commands();
        let plugins: Vec<_> = plugins.map(|(id, c)| (id, c.keys.clone())).collect();
        let plugins = plugins
            .iter()
            .map(|(id, keys)| (id.as_str(), keys.as_str()));
        let own = commands::COMMANDS.iter().map(|c| (c.id, c.keys));
        self.keys = commands::bindings(plugins.chain(own), &self.settings.keys);
    }

    /// Text fields get their keys first, and only pass on what they do not use.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = event.keystroke.key.as_str();
        // Buttons may have the focus as well, but only need the keys that press them.
        let on_pages = self.focus.is_focused(window)
            || !(window.has_focused_input(cx) || matches!(pressed, "enter" | "space"));
        let modifiers = event.keystroke.modifiers;
        let step = if modifiers.shift { 10.0 } else { 1.0 };
        let arrow = match pressed {
            "left" => Some([-1.0, 0.0]),
            "right" => Some([1.0, 0.0]),
            "up" => Some([0.0, -1.0]),
            "down" => Some([0.0, 1.0]),
            _ => None,
        };
        if let Some([x, y]) = arrow.filter(|_| on_pages) {
            if self.session.chosen().is_some() {
                self.session.move_chosen([x * step, y * step]);
                cx.notify();
            } else if !modifiers.modified() {
                self.pan(point(px(-60.0 * x as f32), px(-60.0 * y as f32)), cx);
            }
            return cx.stop_propagation();
        }
        let key = commands::normalized(&event.keystroke);
        let Some(id) = self.keys.get(&key).cloned() else {
            return;
        };
        if on_pages || !(commands::is_plain(&key) || id.starts_with("edit.")) {
            self.run(&id, window, cx);
            cx.stop_propagation();
        }
    }

    // Pens and fingers

    #[cfg(windows)]
    fn pen_input(&mut self, input: pen::Input, window: &mut Window, cx: &mut Context<Self>) {
        let factor = window.scale_factor();
        let place = |[x, y]: [f32; 2]| touch::at(x / factor, y / factor);
        match input {
            pen::Input::Pen(sample) => {
                let position = place(sample.position);
                let input = Input {
                    pressure: sample.pressure,
                    eraser: sample.eraser,
                    modifiers: window.modifiers(),
                    clicks: 1,
                };
                match sample.phase {
                    pen::Phase::Down => self.begin(position, input, window, cx),
                    pen::Phase::Move => self.extend(position, input, cx),
                    pen::Phase::Up => self.finish(Some(position), cx),
                }
            }
            pen::Input::Finger(finger) => {
                self.finger(finger.id, finger.phase, place(finger.position), window, cx);
            }
            pen::Input::Palm => {
                self.touches.clear();
                if self.writing_finger.take().is_some() {
                    self.session.cancel();
                    cx.notify();
                }
            }
        }
    }

    #[cfg(windows)]
    fn finger(
        &mut self,
        id: u32,
        phase: pen::Phase,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = Input {
            clicks: 1,
            ..Input::default()
        };
        let writes = self.settings.touch == settings::Touch::Write
            || self.session.tool().selects()
            || self.session.tool() == Tool::Text;
        match phase {
            pen::Phase::Down => {
                self.touches.down(id, position);
                if self.touches.count() == 1 && writes {
                    self.writing_finger = Some(id);
                    self.begin(position, input, window, cx);
                } else if self.writing_finger.take().is_some() {
                    // The second finger tells that the first one did not mean to write.
                    self.session.cancel();
                    cx.notify();
                }
            }
            pen::Phase::Move => {
                let motion = self.touches.moved(id, position);
                if self.writing_finger == Some(id) {
                    return self.extend(position, input, cx);
                }
                if let Some(motion) = motion {
                    self.pan(motion.offset, cx);
                    let anchor = motion.anchor - self.view.canvas.origin;
                    self.zoom_by(motion.zoom, anchor, cx);
                }
            }
            pen::Phase::Up => {
                self.touches.up(id);
                if self
                    .writing_finger
                    .take_if(|finger| *finger == id)
                    .is_some()
                {
                    self.finish(Some(position), cx);
                }
            }
        }
    }

    // Commands

    /// Shows the new width of the tool. The selection only changes once it is final.
    pub fn preview_width(&mut self, width: f64, cx: &mut Context<Self>) {
        match self.session.tool() {
            Tool::Eraser => self.session.options.eraser_radius = width / 2.0,
            Tool::Text => {
                self.session.options.font_size = width;
                if let Some(text) = self.session.typing_mut() {
                    text.size = width;
                }
            }
            tool => self.session.options.style_mut(tool).width = width,
        }
        cx.notify();
    }

    pub fn with_session(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Session)) {
        self.finish_typing(cx);
        change(&mut self.session);
        cx.notify();
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        self.finish_typing(cx);
        let page = self.session.undo();
        self.reveal(page, cx);
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        self.finish_typing(cx);
        let page = self.session.redo();
        self.reveal(page, cx);
    }

    pub fn use_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.finish_typing(cx);
        self.session.set_tool(tool);
        let id = commands::of_tool(tool);
        if let Some(family) = crate::toolbar::family_of(id) {
            self.panels.last.insert(family, id);
        }
        self.panels.outdated = true;
        cx.notify();
    }

    pub fn use_eraser(&mut self, mode: EraserMode, cx: &mut Context<Self>) {
        self.session.options.eraser = mode;
        self.use_tool(Tool::Eraser, cx);
    }

    pub fn toggle(&mut self, option: fn(&mut Options) -> &mut bool, cx: &mut Context<Self>) {
        let option = option(&mut self.session.options);
        *option = !*option;
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.settings.sidebar = !self.settings.sidebar;
        cx.notify();
    }

    pub fn use_language(
        &mut self,
        code: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.language = code.map(str::to_owned);
        self.apply_settings(window, cx);
    }

    pub fn toggle_columns(&mut self, cx: &mut Context<Self>) {
        self.settings.columns = if self.settings.columns > 1 { 1 } else { 2 };
        self.fit(false, cx);
    }

    pub fn delete(&mut self, cx: &mut Context<Self>) {
        if !self.session.delete_chosen() {
            self.session.delete_parts();
        }
        cx.notify();
    }

    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.session.escape() && !self.forget_read_text() {
            self.close_search(window, cx);
        }
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.finish_typing(cx);
        if self.session.tool() == Tool::PdfText {
            return self.read_whole_page(cx);
        }
        if self.session.tool() == Tool::EditGeometry {
            self.session.select_all_parts();
        } else {
            if !self.session.tool().selects() {
                self.session.set_tool(Tool::SelectRectangle);
            }
            let layers = if self.session.options.all_layers {
                vertex_edit::Layers::Visible
            } else {
                vertex_edit::Layers::Current
            };
            let all = self.session.editor.select_all(self.current_page(), layers);
            self.session.choose(all);
        }
        cx.notify();
    }

    pub fn arrange(&mut self, arrange: Arrange, cx: &mut Context<Self>) {
        if let Some(chosen) = self.session.chosen() {
            let selection = chosen.selection.clone();
            self.session.editor.arrange(&selection, arrange);
        }
        cx.notify();
    }

    /// Changes the color of the tool, and of what is selected.
    pub fn set_color(&mut self, color: Color, cx: &mut Context<Self>) {
        let tool = self.session.tool();
        if tool == Tool::Text {
            self.session.options.text_color = color;
            if let Some(text) = self.session.typing_mut() {
                text.color = color;
            }
        } else {
            self.session.options.style_mut(tool).color = color;
        }
        self.session
            .change_chosen("Change color", |e| vertex_edit::recolored(e, color));
        cx.notify();
    }

    pub fn color(&self) -> Color {
        match self.session.tool() {
            Tool::Text => self.session.options.text_color,
            tool => self.session.options.style(tool).color,
        }
    }

    pub fn set_width(&mut self, width: f64, cx: &mut Context<Self>) {
        self.preview_width(width, cx);
        self.session
            .change_chosen("Change width", |e| vertex_edit::with_width(e, width));
        cx.notify();
    }

    /// Width of the tool, or size of the font.
    pub fn width(&self) -> f64 {
        match self.session.tool() {
            Tool::Eraser => 2.0 * self.session.options.eraser_radius,
            Tool::Text => self.session.options.font_size,
            tool => self.session.options.style(tool).width,
        }
    }

    pub fn fill_area(&mut self, cx: &mut Context<Self>) {
        let opacity = self.session.options.pen.fill.unwrap_or(128);
        self.with_session(cx, |session| session.fill(opacity));
    }

    pub fn add_box(&mut self, cx: &mut Context<Self>) {
        let (page, center) = self.center();
        self.use_tool(Tool::EditGeometry, cx);
        self.session.add_box(page, center);
    }

    pub fn constrain(&mut self, kind: ConstraintKind, window: &mut Window, cx: &mut Context<Self>) {
        if !self.session.possible_constraints().contains(&kind) {
            let message = tr("This constraint does not suit what is selected");
            self.notify_user(Notification::info(message), window, cx);
        } else if !self.session.constrain(kind) {
            let message = tr("The constraint contradicts the others");
            self.notify_user(Notification::warning(message), window, cx);
        }
        cx.notify();
    }

    // Pages and layers

    pub fn add_page(&mut self, cx: &mut Context<Self>) {
        let current = self.current_page();
        let model = &self.session.editor.pages()[current];
        let background = match &model.background {
            // Pages of a PDF are only there once.
            solid @ vertex_xopp::Background::Solid { .. } => solid.clone(),
            _ => Page::default().background,
        };
        let page = Page {
            width: model.width,
            height: model.height,
            background,
            ..Page::default()
        };
        self.session.editor.insert_pages(current + 1, vec![page]);
        self.show_page(current + 1, cx);
    }

    pub fn duplicate_page(&mut self, cx: &mut Context<Self>) {
        let current = self.current_page();
        self.session.editor.duplicate_page(current);
        self.show_page(current + 1, cx);
    }

    pub fn delete_page(&mut self, cx: &mut Context<Self>) {
        let current = self.current_page();
        self.session.cancel();
        self.session.editor.remove_page(current);
        self.session.forget_missing();
        cx.notify();
    }

    pub fn move_page(&mut self, by: isize, cx: &mut Context<Self>) {
        let current = self.current_page();
        let to = current.saturating_add_signed(by);
        self.session.editor.move_page(current, to);
        self.show_page(to, cx);
    }

    pub fn add_layer(&mut self, cx: &mut Context<Self>) {
        let page = self.current_page();
        self.with_session(cx, |session| session.editor.add_layer(page));
    }

    pub fn delete_layer(&mut self, cx: &mut Context<Self>) {
        let page = self.current_page();
        self.with_session(cx, |session| {
            let layer = session.editor.layer(page);
            session.editor.remove_layer(page, layer);
            session.forget_missing();
        });
    }

    pub fn move_layer(&mut self, by: isize, cx: &mut Context<Self>) {
        let page = self.current_page();
        self.with_session(cx, |session| {
            let layer = session.editor.layer(page);
            if let Some(to) = layer.checked_add_signed(by) {
                session.editor.move_layer(page, layer, to);
            }
        });
    }

    pub fn move_selection_to_layer(&mut self, by: isize, cx: &mut Context<Self>) {
        let page = self.current_page();
        self.with_session(cx, |session| {
            let layer = session.editor.layer(page).checked_add_signed(by);
            if let (Some(layer), Some(chosen)) = (layer, session.chosen()) {
                let selection = chosen.selection.clone();
                session.editor.move_to_layer(&selection, layer);
            }
        });
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_component::ActiveTheme;
        self.update_panels(window, cx);
        let theme = cx.theme();
        let (background, foreground, desk) = (theme.background, theme.foreground, theme.muted);
        let sidebar = self.settings.sidebar.then(|| self.sidebar(cx));
        let inspector = self.inspector(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(background)
            .text_color(foreground)
            .text_sm()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_drop(cx.listener(|shell, paths: &ExternalPaths, window, cx| {
                shell.drop_files(paths.paths().to_vec(), window, cx);
            }))
            .child(self.menu_bar(cx))
            .child(self.toolbar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .children(sidebar)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .relative()
                            .bg(desk)
                            .child(self.pages_with_menu(cx))
                            .children(self.typing_field(cx))
                            .children(self.search_bar(cx)),
                    )
                    .children(inspector),
            )
            .child(self.footer(cx))
            .child(self.status_bar(cx))
    }
}
