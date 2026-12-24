// SPDX-License-Identifier: AGPL-3.0-or-later
//! Menus, toolbar, and the bars below the pages. Arranged like in the C++ version.

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::color_picker::ColorPicker;
use gpui_component::input::Input;
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::popover::{Popover, PopoverState};
use gpui_component::slider::Slider;
use gpui_component::{ActiveTheme, Icon, Sizable};
use gpui_kit_assets::IconName;
use serde::{Deserialize, Serialize};
use vertex_edit::{Recognize, Tool};
use vertex_render::Face;
use vertex_xopp::Color;

use crate::canvas::opaque;
use crate::commands::{self, MENUS};
use crate::language::{tr, tr_with};
use crate::look::new_button;
use crate::panels::layer_name;
use crate::pictures::picture;
use crate::settings::Theme;
use crate::shell::Shell;
use crate::{extensions, handwriting};

pub const SEPARATOR: &str = "|";
/// What follows is in another row.
pub const ROW: &str = "/";
/// Starts the name of a group, which is shown as it is.
const GROUP: &str = "# ";

/// Which toolbar is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Workspace {
    #[default]
    Write,
    Geometry,
    Space,
}

const WRITE: &[&str] = &[
    "app.workspace",
    "|",
    "# File",
    "file.save",
    "file.new",
    "file.open",
    "|",
    "file.export",
    "|",
    "# Edit",
    "edit.cut",
    "edit.copy",
    "edit.paste",
    "|",
    "edit.undo",
    "edit.redo",
    "|",
    "# Page",
    "page.first",
    "page.previous",
    "page.next-annotated",
    "page.next",
    "page.last",
    "page.add",
    "page.delete",
    "|",
    "view.sidebar",
    "view.full-screen",
    "|",
    "audio.record",
    "audio.back",
    "audio.play",
    "audio.stop",
    "audio.forward",
    "|",
    "style.font",
    "/",
    "# Tools",
    "tool.pen",
    "tool.eraser",
    "tool.highlighter",
    "tool.laser",
    "tool.pdf-text",
    "# Insert",
    "insert.image",
    "tool.text",
    "insert.formula",
    "# Draw",
    "family.strokes",
    "family.geometry",
    "snap.geometry",
    "|",
    "# Geometry",
    "tool.edit-geometry",
    "family.transform",
    "|",
    "# Snap",
    "snap.angle",
    "snap.grid",
    "|",
    "family.select",
    "tool.vertical-space",
    "tool.hand",
    "|",
    "# Style",
    "style.widths",
    "style.dashes",
    "style.fill",
    "|",
    "# Color",
    "style.colors",
];

const GEOMETRY: &[&str] = &[
    "app.workspace",
    "|",
    "file.save",
    "file.new",
    "file.open",
    "|",
    "edit.undo",
    "edit.redo",
    "|",
    "# Draw",
    "tool.edge",
    "tool.polyline",
    "tool.rectangle",
    "tool.circle",
    "tool.arc",
    "tool.construction-line",
    "tool.construction-circle",
    "|",
    "# Geometry",
    "tool.edit-geometry",
    "geometry.select-all",
    "family.transform",
    "|",
    "# Topology",
    "geometry.weld",
    "geometry.detach",
    "|",
    "# Faces",
    "geometry.fill",
    "geometry.divide",
    "/",
    "# Snap",
    "snap.geometry",
    "snap.grid",
    "snap.angle",
    "|",
    "# View",
    "view.sidebar",
    "view.full-screen",
    "|",
    "# Tools",
    "family.select",
    "tool.hand",
    "tool.eraser",
    "|",
    "# Style",
    "style.widths",
    "style.dashes",
    "style.fill",
    "|",
    "# Color",
    "style.colors",
];

const SPACE: &[&str] = &[
    "app.workspace",
    "|",
    "file.save",
    "file.new",
    "file.open",
    "|",
    "edit.undo",
    "edit.redo",
    "|",
    "# Geometry",
    "tool.edit-geometry",
    "geometry.select-all",
    "geometry.transform",
    "|",
    "# 3D",
    "geometry.box",
    "geometry.extrude",
    "geometry.isometric",
    "geometry.front",
    "geometry.top",
    "geometry.closer",
    "geometry.deeper",
    "|",
    "# Faces",
    "geometry.fill",
    "geometry.divide",
    "/",
    "# View",
    "view.sidebar",
    "view.full-screen",
    "|",
    "# Snap",
    "snap.geometry",
    "snap.grid",
    "snap.angle",
    "|",
    "# Draw",
    "family.geometry",
    "|",
    "# Topology",
    "geometry.weld",
    "geometry.detach",
    "|",
    "# Tools",
    "family.select",
    "tool.hand",
    "tool.eraser",
    "|",
    "# Style",
    "style.widths",
    "style.fill",
    "|",
    "# Color",
    "style.colors",
];

impl Workspace {
    pub const ALL: [Self; 3] = [Self::Write, Self::Geometry, Self::Space];

    /// What the toolbar shows unless the user changed it.
    pub fn standard(self) -> &'static [&'static str] {
        match self {
            Self::Write => WRITE,
            Self::Geometry => GEOMETRY,
            Self::Space => SPACE,
        }
    }

    pub fn name(self) -> SharedString {
        match self {
            Self::Write => tr("Write"),
            Self::Geometry => tr("Geometry"),
            Self::Space => tr("3D"),
        }
    }
}

/// Commands that share a button. It runs the one that was used last, and an arrow next to it shows all.
struct Family {
    id: &'static str,
    label: &'static str,
    commands: &'static [&'static str],
}

const FAMILIES: &[Family] = &[
    Family {
        id: "family.strokes",
        label: "Shapes",
        commands: &[
            "tool.line",
            "tool.ellipse",
            "tool.arrow",
            "tool.double-arrow",
            "tool.axes",
            "tool.spline",
            "tool.recognizer",
        ],
    },
    Family {
        id: "family.geometry",
        label: "Precise geometry",
        commands: &[
            "tool.edge",
            "tool.polyline",
            "tool.rectangle",
            "tool.circle",
            "tool.arc",
            "tool.construction-line",
            "tool.construction-circle",
        ],
    },
    Family {
        id: "family.select",
        label: "Selection",
        commands: &[
            "tool.select-rectangle",
            "tool.select-lasso",
            "tool.select-object",
        ],
    },
    Family {
        id: "family.transform",
        label: "Change geometry",
        commands: &[
            "geometry.transform",
            "geometry.weld",
            "geometry.detach",
            "geometry.fill",
            "geometry.divide",
            "|",
            "geometry.box",
            "geometry.extrude",
            "geometry.isometric",
            "geometry.front",
            "geometry.top",
            "geometry.closer",
            "geometry.deeper",
        ],
    },
];

/// Parts of the toolbar that are more than a button.
const WIDGETS: &[(&str, &str)] = &[
    ("app.workspace", "Workspace"),
    ("style.font", "Font"),
    ("style.widths", "Line width"),
    ("style.dashes", "Dashes"),
    ("style.fill", "Fill"),
    ("style.colors", "Colors"),
];

/// Ids and names of what the toolbar can show apart from commands.
pub fn parts() -> impl Iterator<Item = (&'static str, &'static str)> {
    let families = FAMILIES.iter().map(|family| (family.id, family.label));
    WIDGETS.iter().copied().chain(families)
}

/// The name of a group in the toolbar.
pub fn group(id: &str) -> Option<&str> {
    id.strip_prefix(GROUP)
}

/// Remembers the tool for the button of its family.
pub fn family_of(command: &str) -> Option<&'static str> {
    let own = |family: &&Family| family.commands.contains(&command);
    FAMILIES.iter().find(own).map(|family| family.id)
}

/// Side of a button of the toolbar, and of the picture in it.
const BUTTON: Pixels = px(30.0);
const PICTURE: Pixels = px(22.0);
pub const SMALL_PICTURE: Pixels = px(20.0);

/// The three widths of the toolbar.
fn widths(tool: Tool) -> [f64; 3] {
    match tool {
        Tool::Eraser | Tool::Highlighter => [5.0, 8.5, 14.0],
        _ => [0.85, 1.41, 3.54],
    }
}

/// Shows that something is switched on. The pictures have to stay visible.
pub fn switched_on<T: Styled>(element: T, cx: &App) -> T {
    let color = cx.theme().blue;
    element
        .bg(color.opacity(0.18))
        .border_1()
        .border_color(color.opacity(0.6))
}

/// Puts the picture of a command into a button, or its icon, or its name.
pub fn show_command(button: Button, id: &str, size: Pixels, cx: &App) -> Button {
    if let Some(picture) = picture(id, cx.theme().is_dark()) {
        return button.child(img(picture).size(size));
    }
    match commands::find(id).and_then(|command| command.icon) {
        Some(icon) => button.icon(icon),
        None => button.label(commands::label(id)),
    }
}

/// Adds a command to a menu.
pub fn entry(menu: PopupMenu, id: &'static str, shell: &Entity<Shell>, cx: &App) -> PopupMenu {
    if id == "|" {
        return menu.separator();
    }
    let state = shell.read(cx);
    let command = commands::find(id);
    let changed = state.settings.keys.get(id).map(String::as_str);
    let keys = changed.or(command.map(|command| command.keys));
    let key = keys.and_then(|keys| commands::keys(keys).next());
    let label = commands::label(id);
    let shown = label.clone();
    let shown_picture = picture(id, cx.theme().is_dark());
    let icon = command.and_then(|command| command.icon);
    let item = PopupMenuItem::element(move |_, cx| {
        let key = key.clone().map(|key| shortcut(&key));
        div()
            .flex()
            .flex_1()
            .justify_between()
            .gap_6()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(match (&shown_picture, icon) {
                        (Some(picture), _) => img(picture.clone()).size_4().into_any_element(),
                        (None, Some(icon)) => Icon::new(icon).size_4().into_any_element(),
                        _ => div().size_4().into_any_element(),
                    })
                    .child(shown.clone()),
            )
            .children(key.map(|key| div().text_color(cx.theme().muted_foreground).child(key)))
    })
    .accessibility_label(label)
    .checked(state.is_active(id))
    .disabled(!state.is_enabled(id));
    let shell = shell.clone();
    menu.item(item.on_click(move |_, window, cx| {
        shell.update(cx, |shell, cx| shell.run(id, window, cx));
    }))
}

/// How a shortcut is written for people.
pub fn shortcut(key: &str) -> String {
    let Some(key) = commands::keystroke(key) else {
        return key.to_owned();
    };
    let modifiers = key.modifiers;
    let names = [
        (modifiers.control, "Ctrl"),
        (modifiers.alt, "Alt"),
        (modifiers.shift, "Shift"),
        (modifiers.platform, "Cmd"),
    ];
    let names = names.into_iter().filter(|(used, _)| *used);
    let mut text: String = names.map(|(_, name)| format!("{name}+")).collect();
    let mut letters = key.key.chars();
    text.extend(letters.next().into_iter().flat_map(char::to_uppercase));
    text.extend(letters);
    text
}

/// Color of the bars, and of the lines on them.
fn bar_colors(cx: &App) -> (Hsla, Hsla) {
    let theme = cx.theme();
    (theme.title_bar, theme.border)
}

fn separator(cx: &App) -> Div {
    div().w(px(1.0)).h(px(22.0)).mx_1().bg(bar_colors(cx).1)
}

impl Shell {
    pub fn menu_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (bar, border) = bar_colors(cx);
        let menus = MENUS.iter().map(|(name, ids)| {
            let shell = cx.entity();
            let button = new_button(*name).ghost().xsmall().label(tr(name));
            button.dropdown_menu(move |menu, window, cx| {
                let menu = if *name == "Plugins" {
                    extensions::menu(menu, &shell, cx)
                } else {
                    menu
                };
                let ids = ids.iter();
                let menu = ids.fold(menu, |menu, id| entry(menu, id, &shell, cx));
                let recent = shell.read(cx).settings.recent.clone();
                if *name != "File" || recent.is_empty() {
                    return menu;
                }
                let shell = shell.clone();
                let documents =
                    move |mut menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                        for path in &recent {
                            let (shell, path) = (shell.clone(), path.clone());
                            let item = PopupMenuItem::new(path.display().to_string());
                            menu = menu.item(item.on_click(move |_, window, cx| {
                                shell.update(cx, |shell, cx| {
                                    shell.open_path(path.clone(), window, cx);
                                });
                            }));
                        }
                        menu
                    };
                let menu = menu.separator();
                menu.submenu(tr("Recent documents"), window, cx, documents)
            })
        });
        let menus: Vec<_> = menus.collect();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .px_1()
            .py_0p5()
            .bg(bar)
            .border_b_1()
            .border_color(border)
            .children(menus)
    }

    /// A button that runs a command. `key` tells it apart from others for the same one.
    fn command_button(
        &self,
        key: &'static str,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> Button {
        let mut hint = commands::label(id).to_string();
        let standard = commands::find(id).map_or("", |command| command.keys);
        let changed = self.settings.keys.get(id).map(String::as_str);
        if let Some(key) = commands::keys(changed.unwrap_or(standard)).next() {
            hint = format!("{hint} ({})", shortcut(&key));
        }
        show_command(new_button(key).ghost().small(), id, PICTURE, cx)
            .min_w(BUTTON)
            .h(BUTTON)
            .px_1()
            .tooltip(hint)
            .when(self.is_active(id), |button| switched_on(button, cx))
            .when(!self.is_enabled(id), |button| button.opacity(0.4))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.run(id, window, cx);
                // Shortcuts are only for the pages.
                if shell.typing.is_none() {
                    window.focus(&shell.focus, cx);
                }
            }))
    }

    fn family_button(&self, family: &'static Family, cx: &mut Context<Self>) -> Div {
        let current = commands::of_tool(self.session.tool());
        let last = self.panels.last.get(family.id).copied();
        let shown = if family.commands.contains(&current) {
            current
        } else {
            last.unwrap_or(family.commands[0])
        };
        let shell = cx.entity();
        let menu = new_button((ElementId::from(family.id), "menu"))
            .ghost()
            .xsmall()
            .icon(IconName::ChevronDown)
            .w(px(16.0))
            .h(BUTTON)
            .tooltip(tr(family.label))
            .dropdown_menu(move |menu, _, cx| {
                let ids = family.commands.iter();
                ids.fold(menu, |menu, id| entry(menu, id, &shell, cx))
            });
        let button = self.command_button(family.id, shown, cx);
        // What it looks for matters only while it is used.
        let recognizes = family.commands.contains(&"tool.recognizer")
            && self.session.tool() == Tool::Recognizer
            && handwriting::is_available();
        let wanted = recognizes.then(|| self.recognizer_menu(cx));
        let buttons = div().flex().items_center().child(button).child(menu);
        buttons.children(wanted)
    }

    pub fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (bar, border) = bar_colors(cx);
        let ids = self.settings.toolbar();
        let rows = ids.split(|id| id == ROW).map(|ids| {
            let mut items: Vec<AnyElement> = vec![];
            let mut name = None;
            for (index, id) in ids.iter().enumerate() {
                let item = self.toolbar_item(index, id, cx);
                if group(id).is_some() {
                    items.extend(name.replace(item));
                } else if let Some(name) = name.take() {
                    // The name of a group does not stay behind when the rest moves to the next line.
                    let start = div().flex().items_center().child(name).child(item);
                    items.push(start.into_any_element());
                } else {
                    items.push(item);
                }
            }
            items.extend(name);
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_0p5()
                .px_2()
                .py_0p5()
                .bg(bar)
                .border_b_1()
                .border_color(border)
                .children(items)
        });
        let rows: Vec<_> = rows.collect();
        div().flex().flex_col().children(rows)
    }

    fn toolbar_item(&self, index: usize, id: &str, cx: &mut Context<Self>) -> AnyElement {
        if id == SEPARATOR {
            return separator(cx).into_any_element();
        }
        if let Some(name) = group(id) {
            let color = cx.theme().muted_foreground;
            let label = div().px_1().text_xs().text_color(color);
            return label.child(tr(name)).into_any_element();
        }
        if let Some(family) = FAMILIES.iter().find(|family| family.id == id) {
            return self.family_button(family, cx).into_any_element();
        }
        if let Some(command) = commands::find(id) {
            return self
                .command_button(command.id, command.id, cx)
                .into_any_element();
        }
        let mut plugins = self.plugin_commands();
        if let Some((own, command)) = plugins.find(|(own, _)| own == id) {
            let button = new_button(own.clone()).ghost().small();
            return button
                .label(command.label.clone())
                .on_click(cx.listener(move |shell, _, window, cx| shell.run(&own, window, cx)))
                .into_any_element();
        }
        match id {
            "app.workspace" => self.workspace_menu(cx).into_any_element(),
            "style.font" => self.font_bar(cx).into_any_element(),
            "style.widths" => self.width_bar(cx).into_any_element(),
            "style.dashes" => self.dashes_menu(cx).into_any_element(),
            "style.fill" => self.fill_button(cx).into_any_element(),
            "style.colors" => self.color_bar(cx).into_any_element(),
            // Buttons of plugins that are switched off stay in the settings.
            _ => div().id(("unknown", index)).into_any_element(),
        }
    }

    fn workspace_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.settings.workspace;
        let shell = cx.entity();
        new_button("workspace")
            .outline()
            .small()
            .min_w(px(104.0))
            .label(current.name())
            .dropdown_caret(true)
            .tooltip(tr("Workspace"))
            .dropdown_menu(move |menu, _, _| {
                Workspace::ALL.into_iter().fold(menu, |menu, workspace| {
                    let shell = shell.clone();
                    let item = PopupMenuItem::new(workspace.name());
                    let item = item.checked(workspace == current);
                    menu.item(item.on_click(move |_, _, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.settings.workspace = workspace;
                            cx.notify();
                        });
                    }))
                })
            })
    }

    /// Three widths, and any other one.
    fn width_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tool = self.session.tool();
        // The size of texts is next to their font.
        let current = (tool != Tool::Text).then(|| self.width());
        let choices = [
            ("style.fine", tr("Fine")),
            ("style.medium", tr("Medium")),
            ("style.thick", tr("Thick")),
        ];
        let dark = cx.theme().is_dark();
        let choices = choices.into_iter().zip(widths(tool));
        let choices = choices.map(|((id, name), width)| {
            let is_current = current.is_some_and(|current| (current - width).abs() < 0.005);
            new_button(id)
                .ghost()
                .small()
                .w(BUTTON)
                .h(BUTTON)
                .children(picture(id, dark).map(|picture| img(picture).size(PICTURE)))
                .tooltip(name)
                .when(is_current, |button| switched_on(button, cx))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    if shell.session.tool() != Tool::Text {
                        shell.set_width(width, cx);
                        shell.panels.outdated = true;
                    }
                }))
        });
        let choices: Vec<_> = choices.collect();
        let slider = self.panels.width.clone();
        let label = current.map_or_else(String::new, |width| format!("{width:.2}"));
        let other = Popover::new("width")
            .trigger(
                new_button("width-button")
                    .ghost()
                    .small()
                    .label(label)
                    .dropdown_caret(true)
                    .tooltip(tr("Line width")),
            )
            .content(move |_, _, _| {
                div()
                    .w(px(220.0))
                    .p_2()
                    .cursor_pointer()
                    .child(Slider::new(&slider))
            });
        let bar = div().flex().items_center().children(choices);
        bar.when(tool != Tool::Text, |bar| bar.child(other))
    }

    fn fill_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tool = self.session.tool();
        let filled = self.session.options.style(tool).fill.is_some();
        new_button("fill")
            .ghost()
            .small()
            .w(BUTTON)
            .h(BUTTON)
            .children(
                picture("style.fill", cx.theme().is_dark())
                    .map(|picture| img(picture).size(PICTURE)),
            )
            .tooltip(tr("Fill"))
            .when(filled, |button| switched_on(button, cx))
            .on_click(cx.listener(move |shell, _, _, cx| {
                let style = shell.session.options.style_mut(tool);
                style.fill = if filled { None } else { Some(128) };
                cx.notify();
            }))
    }

    fn dashes_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let styles = || -> [(&'static str, SharedString, &'static [f64]); 4] {
            [
                ("dashes.solid", tr("Solid"), &[]),
                ("dashes.dashed", tr("Dashed"), &[6.0, 3.0]),
                ("dashes.dotted", tr("Dotted"), &[0.5, 3.0]),
                (
                    "dashes.mixed",
                    tr("Dashed and dotted"),
                    &[6.0, 3.0, 0.5, 3.0],
                ),
            ]
        };
        let tool = self.session.tool();
        let current = self.session.options.style(tool).dashes.clone();
        let shown = styles().into_iter().find(|(.., dashes)| current == *dashes);
        let shown = shown.map_or("dashes.solid", |(id, ..)| id);
        let shell = cx.entity();
        let picture = picture(shown, cx.theme().is_dark());
        new_button("dashes")
            .ghost()
            .small()
            .h(BUTTON)
            .px_1()
            .children(picture.map(|picture| img(picture).size(PICTURE)))
            .dropdown_caret(true)
            .tooltip(tr("Dashes"))
            .dropdown_menu(move |mut menu, _, _| {
                for (_, name, dashes) in styles() {
                    let shell = shell.clone();
                    let item = PopupMenuItem::new(name).checked(current == dashes);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.session.options.style_mut(tool).dashes = dashes.to_vec();
                            cx.notify();
                        });
                    }));
                }
                menu
            })
    }

    fn color_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.color();
        let (halo, border) = (cx.theme().blue, cx.theme().foreground.opacity(0.35));
        let hover = cx.theme().foreground.opacity(0.25);
        let mut swatches = vec![];
        for (index, code) in self.settings.palette.iter().enumerate() {
            let Ok(value) = u32::from_str_radix(code.trim_start_matches('#'), 16) else {
                continue;
            };
            let color = Color::hex(value);
            let ring = if color == current {
                halo
            } else {
                gpui::transparent_black()
            };
            let dot = div().size_4().rounded_full().bg(opaque(color));
            let swatch = div()
                .id(("color", index))
                .p(px(2.0))
                .rounded_full()
                .border_2()
                .border_color(ring)
                .hover(|swatch| swatch.bg(hover))
                .child(dot.border_1().border_color(border))
                .cursor_pointer()
                // Keeps the text field focused.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.set_color(color, cx);
                    shell.panels.outdated = true;
                }));
            swatches.push(swatch);
        }
        div().flex().items_center().children(swatches).child(
            div()
                .ml_1()
                .cursor_pointer()
                .child(ColorPicker::new(&self.panels.color).small()),
        )
    }

    /// The font of texts. The button shows it and opens the dialog.
    fn font_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.look();
        let fonts = &self.panels.fonts;
        let face = fonts.face(&look.font);
        let size = (look.size * 10.0).round() / 10.0;
        let name = div()
            .max_w(px(200.0))
            .truncate()
            .font(fonts.typeface(&face))
            .child(face.name());
        let choose = new_button("font")
            .outline()
            .small()
            .h(BUTTON)
            .px_2()
            .child(div().flex().gap_3().child(name).child(size.to_string()))
            .tooltip(tr("Choose font"))
            // Keeps the text field focused.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(|shell, _, window, cx| shell.choose_font(window, cx)));
        let style = |id: &'static str, icon, hint: SharedString, on: bool, new: Face| {
            let new = new.description();
            new_button(id)
                .ghost()
                .small()
                .w(BUTTON)
                .h(BUTTON)
                .icon(icon)
                .tooltip(hint)
                .when(on, |button| switched_on(button, cx))
                // Keeps the text field focused.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.change_look(|look| look.font.clone_from(&new), cx);
                }))
        };
        let (bold, italic) = (face.is_bold(), face.italic);
        let bolder = Face {
            weight: if bold { 400 } else { 700 },
            ..face.clone()
        };
        let slanted = Face {
            italic: !italic,
            ..face
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(choose)
            .child(style("bold", IconName::Bold, tr("Bold"), bold, bolder))
            .child(style(
                "italic",
                IconName::Italic,
                tr("Italic"),
                italic,
                slanted,
            ))
    }

    /// What the recognizer looks for.
    fn recognizer_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let choices = || {
            [
                (Recognize::Everything, tr("Shapes and text")),
                (Recognize::Shapes, tr("Only shapes")),
                (Recognize::Text, tr("Only text")),
            ]
        };
        let current = self.session.options.recognize;
        let name = choices().into_iter().find(|(choice, _)| *choice == current);
        let shell = cx.entity();
        new_button("recognize")
            .ghost()
            .small()
            .label(name.map_or_else(SharedString::default, |(_, name)| name))
            .dropdown_caret(true)
            .tooltip(tr("What the recognizer turns your writing into"))
            .dropdown_menu(move |menu, _, _| {
                choices().into_iter().fold(menu, |menu, (choice, name)| {
                    let shell = shell.clone();
                    let item = PopupMenuItem::new(name).checked(choice == current);
                    menu.item(item.on_click(move |_, _, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.session.options.recognize = choice;
                            cx.notify();
                        });
                    }))
                })
            })
    }

    /// The current layer. The menu above it has all of them.
    fn layer_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = self.current_page();
        let current = self.session.editor.layer(page);
        let layers = &self.session.editor.pages()[page].layers;
        let name = layers.get(current).map(|layer| layer_name(layer, current));
        let shell = cx.entity();
        let button = new_button("layer-menu")
            .ghost()
            .small()
            .h(BUTTON)
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(name.unwrap_or_default()),
            )
            .child(Icon::new(IconName::ChevronUp).small())
            .tooltip(tr("Current layer"));
        Popover::new("layers-menu")
            .anchor(Anchor::BottomLeft)
            .trigger(button)
            .p_1()
            .content(move |_, _, cx| layer_choices(&shell, page, cx))
    }

    /// The page, the layer, and the zoom.
    pub fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pages = self.session.editor.pages().len();
        let number = Input::new(&self.panels.page).small();
        let step = |id: &'static str, icon| {
            let button = new_button((ElementId::from(id), "step"));
            let button = button.ghost().small().icon(icon);
            button
                .tooltip(commands::label(id))
                .on_click(cx.listener(move |shell, _, window, cx| shell.run(id, window, cx)))
        };
        let steps = [
            step("page.previous", IconName::Minus),
            step("page.next", IconName::Plus),
        ];
        let (icon, hint, theme) = if cx.theme().is_dark() {
            (IconName::Sun, tr("Light theme"), Theme::Light)
        } else {
            (IconName::Moon, tr("Dark theme"), Theme::Dark)
        };
        let theme = new_button("theme")
            .ghost()
            .small()
            .w(BUTTON)
            .h(BUTTON)
            .icon(icon)
            .tooltip(hint)
            .on_click(cx.listener(move |shell, _, window, cx| shell.use_theme(theme, window, cx)));
        let buttons = |ids: &[&'static str], cx: &mut Context<Self>| {
            let buttons = ids.iter().map(|id| self.command_button(id, id, cx));
            buttons.collect::<Vec<_>>()
        };
        let before = buttons(
            &[
                "view.columns",
                "view.zoom-reset",
                "view.fit-page",
                "view.zoom-out",
            ],
            cx,
        );
        let after = buttons(&["view.zoom-in"], cx);
        let (bar, border) = bar_colors(cx);
        div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_0p5()
            .bg(bar)
            .border_t_1()
            .border_color(border)
            .child(tr("Page"))
            .child(div().w(px(48.0)).child(number))
            .children(steps)
            .child(tr_with("of {}", pages))
            .child(separator(cx))
            .child(tr("Layer"))
            .child(self.layer_menu(cx))
            .child(div().flex_1())
            .child(theme)
            .child(separator(cx))
            .children(before)
            .child(
                div()
                    .w(px(136.0))
                    .mx_2()
                    .cursor_pointer()
                    .child(Slider::new(&self.panels.zoom)),
            )
            .children(after)
            .child(
                div()
                    .w(px(48.0))
                    .text_right()
                    .child(format!("{:.0}%", self.view.zoom * 100.0)),
            )
    }

    pub fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let modified = if self.session.editor.is_modified() {
            "*"
        } else {
            ""
        };
        let (bar, border) = bar_colors(cx);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .px_3()
            .py_0p5()
            .text_xs()
            .bg(bar)
            .border_t_1()
            .border_color(border)
            .child(format!("{}{modified}", self.name()))
            .child(div().flex_1().truncate().child(self.status.clone()))
            .children(self.sound_state())
            .child(commands::label(commands::of_tool(self.session.tool())))
    }
}

/// What the menu of the layers shows: like in Xournal++, everything can be hidden from there.
fn layer_choices(
    shell: &Entity<Shell>,
    page: usize,
    cx: &mut Context<PopoverState>,
) -> impl IntoElement + use<> {
    let state = shell.read(cx);
    let editor = &state.session.editor;
    let current = editor.layer(page);
    let Some(content) = editor.pages().get(page) else {
        return div();
    };
    let hover = cx.theme().accent;
    let row = |id: ElementId| {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .h(px(28.0))
            .rounded_md()
            .cursor_pointer()
            .hover(|row| row.bg(hover))
    };
    let all = |id: &'static str, name: &'static str, visible: bool| {
        let shell = shell.clone();
        let row = row(id.into()).pl(px(32.0)).child(tr(name));
        row.on_click(move |_, _, cx| {
            shell.update(cx, |shell, cx| shell.show_all_layers(page, visible, cx));
        })
    };
    let check = |id: ElementId, visible: bool, layer: Option<usize>| {
        let shell = shell.clone();
        let check = Checkbox::new(id).label(tr("show")).checked(visible);
        let check = check.on_click(move |visible, _, cx| {
            shell.update(cx, |shell, cx| shell.show_layer(page, layer, *visible, cx));
        });
        // The row below would select the layer.
        let check = div().id("check").cursor_pointer().child(check);
        check.on_click(|_, _, cx| cx.stop_propagation())
    };
    let layers = content.layers.iter().enumerate().rev();
    let layers = layers.map(|(index, layer)| {
        let shell = shell.clone();
        let mark = div().size_4().when(index == current, |mark| {
            mark.child(Icon::new(IconName::Check).size_4())
        });
        row(("choose-layer", index).into())
            .child(mark)
            .child(div().flex_1().truncate().child(layer_name(layer, index)))
            .child(check(
                ("show-layer", index).into(),
                layer.visible,
                Some(index),
            ))
            .on_click(cx.listener(move |popover, _, window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.finish_typing(cx);
                    shell.session.editor.select_layer(page, index);
                    cx.notify();
                });
                popover.dismiss(window, cx);
            }))
    });
    let layers: Vec<_> = layers.collect();
    let background = div()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .h(px(28.0))
        .child(div().size_4())
        .child(div().flex_1().child(tr("Background")))
        .child(check(
            "show-background".into(),
            content.background_visible,
            None,
        ));
    let add = {
        let shell = shell.clone();
        let row = row("add-layer".into()).pl(px(32.0));
        row.child(tr("Add layer"))
            .on_click(cx.listener(move |popover, _, window, cx| {
                shell.update(cx, |shell, cx| shell.add_layer(cx));
                popover.dismiss(window, cx);
            }))
    };
    let line = || div().h(px(1.0)).my_1().bg(cx.theme().border);
    div()
        .w(px(260.0))
        .text_sm()
        .child(all("show-all", "Show all", true))
        .child(all("hide-all", "Hide all", false))
        .child(line())
        .child(add)
        .child(line())
        .children(layers)
        .child(background)
}

#[cfg(test)]
mod tests {
    // Not everything, as GPUI has another `test`.
    use super::{FAMILIES, Workspace, family_of, group, parts, shortcut};
    use crate::commands::find;
    use crate::pictures::picture;
    use std::collections::HashSet;

    #[test]
    fn shortcuts_are_readable() {
        assert_eq!(shortcut("ctrl-shift-s"), "Ctrl+Shift+S");
        assert_eq!(shortcut("delete"), "Delete");
    }

    #[test]
    fn toolbars_consist_of_what_exists() {
        let parts: HashSet<_> = parts().map(|(id, _)| id).collect();
        for workspace in Workspace::ALL {
            let mut used = HashSet::new();
            for id in workspace.standard() {
                if matches!(*id, "|" | "/") || group(id).is_some() {
                    continue;
                }
                assert!(used.insert(id), "{id} is there twice");
                assert!(parts.contains(id) || find(id).is_some(), "{id}");
                let has_icon = find(id).is_none_or(|c| c.icon.is_some());
                assert!(has_icon || picture(id, false).is_some(), "{id}");
            }
            assert!(used.contains(&"app.workspace"), "no way back");
        }
        let commands = FAMILIES.iter().flat_map(|family| family.commands);
        for id in commands.filter(|id| **id != "|") {
            assert!(find(id).is_some(), "{id}");
        }
        assert_eq!(family_of("tool.spline"), Some("family.strokes"));
        assert_eq!(family_of("tool.pen"), None);
    }
}
