// SPDX-License-Identifier: AGPL-3.0-or-later
//! Everything the user can do that has a name. Menus, toolbar, and shortcuts refer to these.

use std::collections::{BTreeMap, HashMap};

use gpui::{Context, Keystroke, OperatingSystem, SharedString, Window};
use gpui_kit_assets::IconName as Icon;
use vertex_edit::{Arrange, EraserMode, Side, Tool};
use vertex_geometry::ConstraintKind;

use crate::reading::Mark;
use crate::settings::Theme;
use crate::shell::Shell;

type Run = fn(&mut Shell, &mut Window, &mut Context<Shell>);

pub struct Command {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: Option<Icon>,
    /// Separated by spaces. `mod` is the main modifier key of the platform.
    pub keys: &'static str,
    pub run: Run,
}

macro_rules! commands {
    ($($id:literal, $label:literal, $icon:expr, $keys:literal, $run:expr;)*) => {
        &[$(Command { id: $id, label: $label, icon: $icon, keys: $keys, run: $run },)*]
    };
}

pub static COMMANDS: &[Command] = commands![
    "file.new", "New", Some(Icon::FilePlus), "mod-n", |s, w, cx| s.new_document(w, cx);
    "file.open", "Open", Some(Icon::FolderOpen), "mod-o", |s, w, cx| s.open(w, cx);
    "file.save", "Save", Some(Icon::Save), "mod-s", |s, w, cx| s.save(w, cx);
    "file.save-as", "Save as", None, "mod-shift-s", |s, w, cx| s.save_as(w, cx);
    "file.export", "Export", Some(Icon::FileDown), "mod-e", |s, w, cx| s.show_export(w, cx);
    "file.quit", "Quit", None, "mod-q", |s, w, cx| s.quit(w, cx);

    "edit.undo", "Undo", Some(Icon::Undo2), "mod-z", |s, _, cx| s.undo(cx);
    "edit.redo", "Redo", Some(Icon::Redo2), "mod-y mod-shift-z", |s, _, cx| s.redo(cx);
    "edit.cut", "Cut", Some(Icon::Scissors), "mod-x", |s, _, cx| s.cut(cx);
    "edit.copy", "Copy", Some(Icon::Copy), "mod-c", |s, _, cx| s.copy(cx);
    "edit.paste", "Paste", Some(Icon::ClipboardPaste), "mod-v", |s, w, cx| s.paste(w, cx);
    "edit.duplicate", "Duplicate", None, "mod-d", |s, _, cx| s.duplicate(cx);
    "edit.delete", "Delete", Some(Icon::Trash), "delete backspace", |s, _, cx| s.delete(cx);
    "edit.select-all", "Select all", None, "mod-a", |s, _, cx| s.select_all(cx);
    "edit.escape", "Finish or deselect", None, "escape enter", |s, w, cx| s.escape(w, cx);
    "edit.front", "Bring to front", Some(Icon::BringToFront), "mod-shift-]", |s, _, cx| s.arrange(Arrange::Front, cx);
    "edit.forward", "Bring forward", None, "mod-]", |s, _, cx| s.arrange(Arrange::Forward, cx);
    "edit.backward", "Send backward", None, "mod-[", |s, _, cx| s.arrange(Arrange::Backward, cx);
    "edit.back", "Send to back", Some(Icon::SendToBack), "mod-shift-[", |s, _, cx| s.arrange(Arrange::Back, cx);
    "edit.find", "Search", Some(Icon::Search), "mod-f", |s, w, cx| s.show_search(w, cx);
    "edit.find-next", "Next match", None, "f3", |s, _, cx| s.show_found(1, cx);
    "edit.find-previous", "Previous match", None, "shift-f3", |s, _, cx| s.show_found(-1, cx);
    "edit.customize", "Shortcuts and toolbar", None, "", |s, w, cx| s.customize(w, cx);
    "edit.settings", "Settings", Some(Icon::Settings), "mod-,", |s, w, cx| s.show_settings(w, cx);

    "edit.to-text", "Convert handwriting to text", None, "", |s, w, cx| s.convert_to_text(w, cx);
    "insert.image", "Image", Some(Icon::Image), "", |s, w, cx| s.insert_image(w, cx);

    "insert.formula", "Insert formula", Some(Icon::Sigma), "mod-shift-l", |s, w, cx| s.insert_formula(w, cx);
    "edit.formula", "Edit formula", None, "", |s, w, cx| s.edit_formula(w, cx);

    "page.add", "Add page", Some(Icon::Plus), "mod-shift-n", |s, _, cx| s.add_page(cx);
    "page.duplicate", "Duplicate page", None, "", |s, _, cx| s.duplicate_page(cx);
    "page.delete", "Delete page", None, "", |s, _, cx| s.delete_page(cx);
    "page.up", "Move page up", None, "", |s, _, cx| s.move_page(-1, cx);
    "page.down", "Move page down", None, "", |s, _, cx| s.move_page(1, cx);
    "page.format", "Page format and background", None, "", |s, w, cx| s.show_page_format(w, cx);
    "page.next", "Next page", Some(Icon::ChevronRight), "pagedown", |s, _, cx| s.turn_page(1, cx);
    "page.previous", "Previous page", Some(Icon::ChevronLeft), "pageup", |s, _, cx| s.turn_page(-1, cx);
    "page.next-annotated", "Next page with content", None, "", |s, _, cx| s.show_next_annotated(cx);
    "page.first", "First page", Some(Icon::ChevronFirst), "mod-home", |s, _, cx| s.show_page(0, cx);
    "page.last", "Last page", Some(Icon::ChevronLast), "mod-end", |s, _, cx| s.show_page(usize::MAX, cx);
    "page.go-to", "Go to page", None, "mod-g", |s, w, cx| s.ask_for_page(w, cx);

    "layer.add", "Add layer", Some(Icon::Layers), "", |s, _, cx| s.add_layer(cx);
    "layer.delete", "Delete layer", None, "", |s, _, cx| s.delete_layer(cx);
    "layer.up", "Move layer up", None, "", |s, _, cx| s.move_layer(1, cx);
    "layer.down", "Move layer down", None, "", |s, _, cx| s.move_layer(-1, cx);
    "layer.rename", "Rename layer", None, "", |s, w, cx| s.rename_layer(w, cx);
    "layer.move-selection-up", "Move selection to the layer above", None, "", |s, _, cx| s.move_selection_to_layer(1, cx);
    "layer.move-selection-down", "Move selection to the layer below", None, "", |s, _, cx| s.move_selection_to_layer(-1, cx);

    "view.zoom-in", "Zoom in", Some(Icon::ZoomIn), "mod-= mod-+", |s, _, cx| s.zoom_centered(1.2, cx);
    "view.zoom-out", "Zoom out", Some(Icon::ZoomOut), "mod--", |s, _, cx| s.zoom_centered(1.0 / 1.2, cx);
    "view.zoom-reset", "Original size", Some(Icon::Search), "mod-0", |s, _, cx| s.zoom_to(1.0, cx);
    "view.fit-width", "Fit width", Some(Icon::MoveHorizontal), "mod-1", |s, _, cx| s.fit(false, cx);
    "view.fit-page", "Fit page", Some(Icon::Fullscreen), "mod-2", |s, _, cx| s.fit(true, cx);
    "view.columns", "Two pages side by side", None, "", |s, _, cx| s.toggle_columns(cx);
    "view.sidebar", "Sidebar", Some(Icon::PanelLeft), "f9", |s, _, cx| s.toggle_sidebar(cx);
    "view.layers", "Show layers", Some(Icon::Layers), "", |s, _, cx| s.show_layers(cx);
    "theme.system", "Theme of the system", None, "", |s, w, cx| s.use_theme(Theme::System, w, cx);
    "theme.light", "Light theme", Some(Icon::Sun), "", |s, w, cx| s.use_theme(Theme::Light, w, cx);
    "theme.dark", "Dark theme", Some(Icon::Moon), "", |s, w, cx| s.use_theme(Theme::Dark, w, cx);
    "view.full-screen", "Full screen", None, "f11", |_, w, _| w.toggle_fullscreen();

    "tool.hand", "Hand", Some(Icon::Hand), "h", |s, _, cx| s.use_tool(Tool::Hand, cx);
    "tool.pen", "Pen", Some(Icon::Pen), "p", |s, _, cx| s.use_tool(Tool::Pen, cx);
    "tool.highlighter", "Highlighter", Some(Icon::Highlighter), "m", |s, _, cx| s.use_tool(Tool::Highlighter, cx);
    "tool.eraser", "Eraser", Some(Icon::Eraser), "e", |s, _, cx| s.use_tool(Tool::Eraser, cx);
    "tool.laser", "Laser pointer", Some(Icon::Sparkles), "", |s, _, cx| s.use_tool(Tool::Laser, cx);
    "text.font", "Choose font", None, "", |s, w, cx| s.choose_font(w, cx);
    "tool.text", "Text", Some(Icon::Type), "t", |s, _, cx| s.use_tool(Tool::Text, cx);
    "tool.pdf-text", "Select text of the PDF", Some(Icon::ScanText), "", |s, _, cx| s.use_tool(Tool::PdfText, cx);
    "tool.select-rectangle", "Select rectangle", Some(Icon::SquareDashedMousePointer), "s", |s, _, cx| s.use_tool(Tool::SelectRectangle, cx);
    "tool.select-lasso", "Select with lasso", Some(Icon::Lasso), "l", |s, _, cx| s.use_tool(Tool::SelectLasso, cx);
    "tool.select-object", "Select object", Some(Icon::MousePointer2), "o", |s, _, cx| s.use_tool(Tool::SelectObject, cx);
    "tool.vertical-space", "Vertical space", Some(Icon::BetweenHorizontalStart), "v", |s, _, cx| s.use_tool(Tool::VerticalSpace, cx);
    "tool.line", "Line", Some(Icon::Slash), "", |s, _, cx| s.use_tool(Tool::Line, cx);
    "tool.ellipse", "Ellipse", None, "", |s, _, cx| s.use_tool(Tool::Ellipse, cx);
    "tool.arrow", "Arrow", Some(Icon::MoveUpRight), "", |s, _, cx| s.use_tool(Tool::Arrow, cx);
    "tool.double-arrow", "Double arrow", Some(Icon::MoveHorizontal), "", |s, _, cx| s.use_tool(Tool::DoubleArrow, cx);
    "tool.axes", "Coordinate system", Some(Icon::ChartLine), "", |s, _, cx| s.use_tool(Tool::Axes, cx);
    "tool.spline", "Spline", Some(Icon::Spline), "", |s, _, cx| s.use_tool(Tool::Spline, cx);
    "tool.recognizer", "Shape recognizer", Some(Icon::Shapes), "r", |s, _, cx| s.use_tool(Tool::Recognizer, cx);
    "tool.rectangle", "Rectangle", Some(Icon::Square), "", |s, _, cx| s.use_tool(Tool::Rectangle, cx);
    "tool.edge", "Edge", None, "", |s, _, cx| s.use_tool(Tool::Edge, cx);
    "tool.polyline", "Polyline", Some(Icon::Waypoints), "", |s, _, cx| s.use_tool(Tool::Polyline, cx);
    "tool.circle", "Circle", Some(Icon::Circle), "", |s, _, cx| s.use_tool(Tool::Circle, cx);
    "tool.arc", "Arc", None, "", |s, _, cx| s.use_tool(Tool::Arc, cx);
    "tool.construction-line", "Construction line", None, "", |s, _, cx| s.use_tool(Tool::ConstructionLine, cx);
    "tool.construction-circle", "Construction circle", Some(Icon::CircleDashed), "", |s, _, cx| s.use_tool(Tool::ConstructionCircle, cx);
    "tool.edit-geometry", "Edit geometry", Some(Icon::SquareMousePointer), "g", |s, _, cx| s.use_tool(Tool::EditGeometry, cx);

    "text.highlight", "Highlight selected text", None, "", |s, _, cx| s.mark_text(Mark::Highlight, cx);
    "text.underline", "Underline selected text", None, "", |s, _, cx| s.mark_text(Mark::Underline, cx);
    "text.strike-through", "Strike through selected text", None, "", |s, _, cx| s.mark_text(Mark::StrikeThrough, cx);

    "eraser.cut", "Erase parts of strokes", None, "", |s, _, cx| s.use_eraser(EraserMode::Cut, cx);
    "eraser.delete", "Erase whole elements", None, "", |s, _, cx| s.use_eraser(EraserMode::Delete, cx);
    "eraser.whiteout", "Whiteout", None, "", |s, _, cx| s.use_eraser(EraserMode::Whiteout, cx);

    "snap.geometry", "Snap to geometry", Some(Icon::Magnet), "", |s, _, cx| s.toggle(|o| &mut o.snap_geometry, cx);
    "snap.grid", "Snap to grid", Some(Icon::Grid3x3), "", |s, _, cx| s.toggle(|o| &mut o.snap_grid, cx);
    "snap.angle", "Snap to angles", None, "", |s, _, cx| s.toggle(|o| &mut o.snap_angle, cx);
    "select.all-layers", "Select on all layers", None, "", |s, _, cx| s.toggle(|o| &mut o.all_layers, cx);
    "pen.pressure", "Pen pressure", None, "", |s, _, cx| s.toggle(|o| &mut o.pressure, cx);
    "pen.smooth", "Smooth handwriting", None, "", |s, _, cx| s.toggle(|o| &mut o.smooth, cx);

    "geometry.weld", "Merge vertices", None, "", |s, _, cx| s.with_session(cx, |s| s.weld());
    "geometry.detach", "Detach edges", Some(Icon::Unlink), "", |s, _, cx| s.with_session(cx, |s| s.detach());
    "geometry.fill", "Fill area", None, "", |s, _, cx| s.fill_area(cx);
    "geometry.divide", "Divide face", None, "", |s, _, cx| s.with_session(cx, |s| s.divide());
    "geometry.select-all", "Select all vertices", None, "", |s, _, cx| s.with_session(cx, |s| s.select_all_parts());
    "geometry.transform", "Scale and rotate exactly", None, "", |s, w, cx| s.ask_for_transform(w, cx);
    "geometry.box", "Add box", Some(Icon::Box), "", |s, _, cx| s.add_box(cx);
    "geometry.extrude", "Extrude", Some(Icon::Axis3d), "", |s, _, cx| s.with_session(cx, |s| s.extrude(48.0));
    "geometry.deeper", "Move away", Some(Icon::ArrowUpToLine), "", |s, _, cx| s.with_session(cx, |s| s.move_in_depth(12.0));
    "geometry.closer", "Move closer", Some(Icon::ArrowDownToLine), "", |s, _, cx| s.with_session(cx, |s| s.move_in_depth(-12.0));
    "geometry.front", "View from the front", None, "", |s, _, cx| s.with_session(cx, |s| s.look_from(Side::Front));
    "geometry.top", "View from above", None, "", |s, _, cx| s.with_session(cx, |s| s.look_from(Side::Top));
    "geometry.isometric", "Isometric view", None, "", |s, _, cx| s.with_session(cx, |s| s.look_from(Side::Isometric));

    "constraint.coincident", "Coincident", None, "", |s, w, cx| s.constrain(ConstraintKind::Coincident, w, cx);
    "constraint.horizontal", "Horizontal", None, "", |s, w, cx| s.constrain(ConstraintKind::Horizontal, w, cx);
    "constraint.vertical", "Vertical", None, "", |s, w, cx| s.constrain(ConstraintKind::Vertical, w, cx);
    "constraint.parallel", "Parallel", None, "", |s, w, cx| s.constrain(ConstraintKind::Parallel, w, cx);
    "constraint.perpendicular", "Perpendicular", None, "", |s, w, cx| s.constrain(ConstraintKind::Perpendicular, w, cx);
    "constraint.equal-length", "Equal length", None, "", |s, w, cx| s.constrain(ConstraintKind::EqualLength, w, cx);
    "constraint.fixed-length", "Fixed length", None, "", |s, w, cx| s.constrain(ConstraintKind::FixedLength, w, cx);
    "constraint.fixed-angle", "Fixed angle", None, "", |s, w, cx| s.constrain(ConstraintKind::FixedAngle, w, cx);
    "constraint.radius", "Radius", None, "", |s, w, cx| s.constrain(ConstraintKind::Radius, w, cx);
    "constraint.on-edge", "On edge", None, "", |s, w, cx| s.constrain(ConstraintKind::OnEdge, w, cx);

    "audio.record", "Record", Some(Icon::Mic), "", |s, w, cx| s.toggle_recording(w, cx);
    "audio.play", "Play or pause", Some(Icon::Play), "", |s, w, cx| s.play(w, cx);
    "audio.stop", "Stop playing", Some(Icon::Square), "", |s, _, cx| s.stop_playing(cx);
    "audio.back", "Back by five seconds", None, "", |s, _, cx| s.skip(false, cx);
    "audio.forward", "Forward by five seconds", None, "", |s, _, cx| s.skip(true, cx);

    "plugins.manage", "Manage plugins", Some(Icon::Puzzle), "", |s, w, cx| s.manage_plugins(w, cx);

    "language.system", "Language of the system", None, "", |s, w, cx| s.use_language(None, w, cx);
    "language.en", "English", None, "", |s, w, cx| s.use_language(Some("en"), w, cx);
    "language.ro", "Română", None, "", |s, w, cx| s.use_language(Some("ro"), w, cx);

    "help.updates", "Check for updates", None, "", |s, w, cx| s.check_for_updates(false, w, cx);
    "help.about", "About VertexNote", None, "", |s, w, cx| s.show_about(w, cx);
];

pub const MENUS: &[(&str, &[&str])] = &[
    (
        "File",
        &[
            "file.new",
            "file.open",
            "|",
            "file.save",
            "file.save-as",
            "file.export",
            "|",
            "file.quit",
        ],
    ),
    (
        "Edit",
        &[
            "edit.undo",
            "edit.redo",
            "|",
            "edit.cut",
            "edit.copy",
            "edit.paste",
            "edit.duplicate",
            "edit.delete",
            "edit.select-all",
            "select.all-layers",
            "|",
            "edit.formula",
            "edit.to-text",
            "edit.find",
            "edit.find-next",
            "edit.find-previous",
            "|",
            "edit.front",
            "edit.forward",
            "edit.backward",
            "edit.back",
            "|",
            "edit.customize",
            "edit.settings",
        ],
    ),
    (
        "View",
        &[
            "view.zoom-in",
            "view.zoom-out",
            "view.zoom-reset",
            "view.fit-width",
            "view.fit-page",
            "|",
            "view.columns",
            "view.sidebar",
            "view.layers",
            "view.full-screen",
            "|",
            "theme.system",
            "theme.light",
            "theme.dark",
        ],
    ),
    ("Insert", &["insert.image", "insert.formula"]),
    (
        "Page",
        &[
            "page.add",
            "page.duplicate",
            "page.delete",
            "page.up",
            "page.down",
            "page.format",
            "|",
            "page.previous",
            "page.next",
            "page.next-annotated",
            "page.first",
            "page.last",
            "page.go-to",
        ],
    ),
    (
        "Layer",
        &[
            "layer.add",
            "layer.rename",
            "layer.delete",
            "layer.up",
            "layer.down",
            "|",
            "layer.move-selection-up",
            "layer.move-selection-down",
        ],
    ),
    (
        "Tools",
        &[
            "tool.hand",
            "tool.pen",
            "tool.highlighter",
            "tool.eraser",
            "tool.laser",
            "tool.text",
            "tool.pdf-text",
            "|",
            "tool.select-rectangle",
            "tool.select-lasso",
            "tool.select-object",
            "tool.vertical-space",
            "|",
            "tool.recognizer",
            "tool.line",
            "tool.ellipse",
            "tool.arrow",
            "tool.double-arrow",
            "tool.axes",
            "tool.spline",
            "|",
            "eraser.cut",
            "eraser.delete",
            "eraser.whiteout",
            "|",
            "pen.pressure",
            "pen.smooth",
            "|",
            "text.font",
        ],
    ),
    (
        "Geometry",
        &[
            "tool.edit-geometry",
            "tool.rectangle",
            "tool.edge",
            "tool.polyline",
            "tool.circle",
            "tool.arc",
            "tool.construction-line",
            "tool.construction-circle",
            "|",
            "snap.geometry",
            "snap.grid",
            "snap.angle",
            "|",
            "geometry.select-all",
            "geometry.weld",
            "geometry.detach",
            "geometry.fill",
            "geometry.divide",
            "geometry.transform",
            "|",
            "geometry.box",
            "geometry.extrude",
            "geometry.deeper",
            "geometry.closer",
            "geometry.front",
            "geometry.top",
            "geometry.isometric",
        ],
    ),
    (
        "Audio",
        &[
            "audio.record",
            "|",
            "audio.play",
            "audio.stop",
            "audio.back",
            "audio.forward",
        ],
    ),
    ("Plugins", &["plugins.manage"]),
    // Has to be found by those who do not understand the current language, too.
    (
        "Language",
        &["language.system", "|", "language.en", "language.ro"],
    ),
    ("Help", &["help.updates", "help.about"]),
];

pub fn find(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.id == id)
}

/// The keys of the current platform, in the notation of GPUI.
pub fn keys(description: &str) -> impl Iterator<Item = String> + '_ {
    let modifier = if cfg!(target_os = "macos") {
        "cmd-"
    } else {
        "ctrl-"
    };
    let replace = move |key: &str| match key.strip_prefix("mod-") {
        Some(rest) => format!("{modifier}{rest}"),
        None => key.to_owned(),
    };
    description.split_whitespace().map(replace)
}

/// Reads a shortcut. The system only matters for aliases that are not used here.
pub fn keystroke(key: &str) -> Option<Keystroke> {
    Keystroke::parse_with_os(key, OperatingSystem::Windows).ok()
}

/// The same text for the same keys, however they were written.
pub fn normalized(key: &Keystroke) -> String {
    key.unparse(OperatingSystem::Windows)
}

/// Commands by their normalized keys. Later ones count more, and what the user decided counts most.
pub fn bindings<'a>(
    commands: impl Iterator<Item = (&'a str, &'a str)>,
    changed: &BTreeMap<String, String>,
) -> HashMap<String, String> {
    let mut bound = HashMap::new();
    let mut bind = |id: &str, description: &str| {
        for key in keys(description).filter_map(|key| keystroke(&key)) {
            bound.insert(normalized(&key), id.to_owned());
        }
    };
    for (id, standard) in commands.filter(|(id, _)| !changed.contains_key(*id)) {
        bind(id, standard);
    }
    changed.iter().for_each(|(id, keys)| bind(id, keys));
    bound
}

/// Keys that also write text are only for the pages, not for text fields.
pub fn is_plain(key: &str) -> bool {
    let special = ["ctrl-", "cmd-", "alt-", "super-"];
    let function = key.len() > 1 && key.starts_with('f') && key[1..].parse::<u8>().is_ok();
    !special.iter().any(|modifier| key.contains(modifier)) && !function
}

/// Id of the command that selects a tool.
pub fn of_tool(tool: Tool) -> &'static str {
    match tool {
        Tool::Hand => "tool.hand",
        Tool::Pen => "tool.pen",
        Tool::Highlighter => "tool.highlighter",
        Tool::Eraser => "tool.eraser",
        Tool::Laser => "tool.laser",
        Tool::Text => "tool.text",
        Tool::PdfText => "tool.pdf-text",
        Tool::SelectRectangle => "tool.select-rectangle",
        Tool::SelectLasso => "tool.select-lasso",
        Tool::SelectObject => "tool.select-object",
        Tool::VerticalSpace => "tool.vertical-space",
        Tool::Line => "tool.line",
        Tool::Ellipse => "tool.ellipse",
        Tool::Arrow => "tool.arrow",
        Tool::DoubleArrow => "tool.double-arrow",
        Tool::Axes => "tool.axes",
        Tool::Spline => "tool.spline",
        Tool::Recognizer => "tool.recognizer",
        Tool::Rectangle => "tool.rectangle",
        Tool::Edge => "tool.edge",
        Tool::Polyline => "tool.polyline",
        Tool::Circle => "tool.circle",
        Tool::Arc => "tool.arc",
        Tool::ConstructionLine => "tool.construction-line",
        Tool::ConstructionCircle => "tool.construction-circle",
        Tool::EditGeometry => "tool.edit-geometry",
    }
}

impl Shell {
    pub fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(command) = find(id) {
            (command.run)(self, window, cx);
        } else {
            self.run_plugin(id, window, cx);
        }
    }

    /// Whether the command stands for something that is switched on.
    pub fn is_active(&self, id: &str) -> bool {
        let options = &self.session.options;
        match id {
            "snap.geometry" => options.snap_geometry,
            "snap.grid" => options.snap_grid,
            "snap.angle" => options.snap_angle,
            "select.all-layers" => options.all_layers,
            "pen.pressure" => options.pressure,
            "pen.smooth" => options.smooth,
            "theme.system" => self.settings.theme == Theme::System,
            "theme.light" => self.settings.theme == Theme::Light,
            "theme.dark" => self.settings.theme == Theme::Dark,
            "eraser.cut" => options.eraser == EraserMode::Cut,
            "eraser.delete" => options.eraser == EraserMode::Delete,
            "eraser.whiteout" => options.eraser == EraserMode::Whiteout,
            "view.sidebar" => self.settings.sidebar,
            "audio.record" => self.is_recording(),
            "audio.play" => self.is_playing(),
            "view.columns" => self.settings.columns > 1,
            "language.system" => self.settings.language.is_none(),
            _ if id.starts_with("language.") => {
                self.settings.language.as_deref() == id.strip_prefix("language.")
            }
            _ => id == of_tool(self.session.tool()),
        }
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        let selected = self.session.chosen().is_some();
        let parts = self.session.parts().is_some();
        match id {
            "edit.undo" => self.session.editor.undo_name().is_some(),
            "edit.redo" => self.session.editor.redo_name().is_some(),
            "edit.copy" => selected || self.has_read_text(),
            "edit.cut" | "edit.duplicate" => selected,
            "text.highlight" | "text.underline" | "text.strike-through" => self.has_read_text(),
            "edit.delete" => selected || parts,
            "edit.front" | "edit.forward" | "edit.backward" | "edit.back" => selected,
            "layer.move-selection-up" | "layer.move-selection-down" => selected,
            "page.delete" | "page.up" | "page.down" => self.session.editor.pages().len() > 1,
            "geometry.box" => true,
            "edit.formula" => self.has_formula(),
            "edit.to-text" => self.can_read_ink(),
            "audio.play" => self.can_play(),
            "audio.stop" | "audio.back" | "audio.forward" => self.has_player(),
            "geometry.fill" => self.session.can_fill(),
            _ => !id.starts_with("geometry.") || parts,
        }
    }
}

pub fn label(id: &str) -> SharedString {
    find(id).map_or_else(
        || id.to_owned().into(),
        |command| crate::language::tr(command.label),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn everything_refers_to_commands() {
        let ids: HashSet<_> = COMMANDS.iter().map(|command| command.id).collect();
        assert_eq!(ids.len(), COMMANDS.len());
        let used = MENUS.iter().flat_map(|(_, ids)| *ids);
        for id in used.filter(|id| **id != "|") {
            assert!(ids.contains(id), "{id}");
        }
    }

    #[test]
    fn decisions_of_the_user_count_most() {
        let commands = [("a", "f2 f3"), ("b", "f4"), ("c", "f4")];
        let changed = [("a", "f4"), ("b", "")].map(|(id, keys)| (id.to_owned(), keys.to_owned()));
        let bound = bindings(commands.into_iter(), &changed.into_iter().collect());
        assert_eq!(bound.get("f4").map(String::as_str), Some("a"));
        assert_eq!(bound.len(), 1);
        let bound = bindings(commands.into_iter(), &BTreeMap::new());
        assert_eq!(bound.get("f4").map(String::as_str), Some("c"));
    }

    #[test]
    fn shortcuts_are_unique_and_valid() {
        let mut used = HashSet::new();
        for command in COMMANDS {
            for key in keys(command.keys) {
                assert!(keystroke(&key).is_some(), "{key}");
                assert!(
                    used.insert(normalized(&keystroke(&key).unwrap())),
                    "{key} is used twice"
                );
            }
        }
        assert!(is_plain("p") && is_plain("delete") && is_plain("f") && !is_plain("f9"));
        assert!(!is_plain("ctrl-z"));
    }
}
