// SPDX-License-Identifier: AGPL-3.0-or-later
//! Everything around the pages: menus, toolbar, sidebar, and status bar.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_component::input::{Input, InputEvent, InputState, NumberInput};
use gpui_component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_component::slider::{Slider, SliderEvent, SliderState, ValueMapping};
use gpui_component::{ActiveTheme, Icon, Selectable, Sizable};
use gpui_kit_assets::IconName;
use vertex_edit::{CONSTRAINTS, PageId, Recognize, Tool};
use vertex_geometry::{ConstraintId, ConstraintKind};
use vertex_render::{describe_font, font_parts};
use vertex_xopp::Color;

use crate::canvas::opaque;
use crate::commands::{self, MENUS};
use crate::language::{tr, tr_with};
use crate::shell::Shell;
use crate::tiles::to_image;
use crate::typing::Look;
use crate::{extensions, handwriting};

/// Size of the box around the picture of a page.
const THUMBNAIL: Size<f32> = Size {
    width: 150.0,
    height: 190.0,
};
/// Families that every system has.
const GENERIC: [&str; 3] = ["Sans", "Serif", "Mono"];
const FONT_SIZES: [u16; 16] = [6, 8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72, 96];
const WIDTHS: std::ops::RangeInclusive<f32> = 0.25..=40.0;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Pages,
    Layers,
    Outline,
}

struct Thumbnail {
    /// What the picture shows.
    revision: usize,
    image: Arc<RenderImage>,
}

/// An editable value of a constraint.
struct Value {
    constraint: ConstraintId,
    input: Entity<InputState>,
    /// What the field was filled with.
    shown: f64,
    _changes: Subscription,
}

pub struct Panels {
    tab: Tab,
    /// The fields do not show the current options.
    pub outdated: bool,
    color: Entity<ColorPickerState>,
    width: Entity<SliderState>,
    font: Entity<SelectState<SearchableVec<SharedString>>>,
    has_families: bool,
    font_size: Entity<InputState>,
    /// What the fields for texts show.
    look: Option<Look>,
    /// The focus moves from a text to the fields for its look.
    pub styling: bool,
    thumbnails: HashMap<PageId, Thumbnail>,
    drawing: Option<Task<()>>,
    values: Vec<Value>,
    _changes: [Subscription; 5],
}

fn hsla_of(color: Color) -> Hsla {
    opaque(color).into()
}

fn color_of(color: Hsla) -> Color {
    let color = color.to_rgb();
    let channel = |value: f32| (value * 255.0).round() as u8;
    Color {
        r: channel(color.r),
        g: channel(color.g),
        b: channel(color.b),
    }
}

impl Panels {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let color = cx.new(|cx| ColorPickerState::new(window, cx));
        let width = cx.new(|_| {
            SliderState::new()
                .min(*WIDTHS.start())
                .max(*WIDTHS.end())
                .step(0.01)
                .mapping(ValueMapping::Logarithmic)
        });
        let generic = GENERIC.map(SharedString::from).to_vec();
        let font = cx.new(|cx| {
            SelectState::new(SearchableVec::new(generic), None, window, cx).searchable(true)
        });
        let font_size = cx.new(|cx| InputState::new(window, cx));
        let changes = [
            cx.subscribe(&color, |shell, _, event: &ColorPickerEvent, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    shell.set_color(color_of(*color), cx);
                }
            }),
            cx.subscribe(&width, |shell, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(value) => shell.preview_width(f64::from(value.end()), cx),
                SliderEvent::Release(value) => shell.set_width(f64::from(value.end()), cx),
            }),
            cx.subscribe(&font, |shell, _, event: &SelectEvent<_>, cx| {
                if let SelectEvent::Confirm(Some(family)) = event {
                    let family: &SharedString = family;
                    shell.change_look(
                        |look| {
                            let (_, bold, italic) = font_parts(&look.font);
                            look.font = describe_font(family, bold, italic);
                        },
                        cx,
                    );
                }
            }),
            cx.subscribe_in(&font, window, |shell, _, _: &DismissEvent, window, cx| {
                shell.continue_typing(window, cx);
            }),
            cx.subscribe_in(&font_size, window, |shell, input, event, window, cx| {
                let done = matches!(event, InputEvent::PressEnter { .. });
                if done || matches!(event, InputEvent::Blur) {
                    let size = input.read(cx).value().trim().replace(',', ".").parse();
                    shell.set_font_size(size.unwrap_or(0.0), cx);
                }
                if done {
                    shell.continue_typing(window, cx);
                }
            }),
        ];
        Self {
            tab: Tab::Pages,
            outdated: true,
            color,
            width,
            font,
            has_families: false,
            font_size,
            look: None,
            styling: false,
            thumbnails: HashMap::new(),
            drawing: None,
            values: vec![],
            _changes: changes,
        }
    }

    /// Images that must not be used after the document was closed.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.drawing = None;
        self.values.clear();
        self.thumbnails.drain().map(|(_, t)| t.image).collect()
    }
}

/// Adds a command to a menu.
fn entry(menu: PopupMenu, id: &'static str, shell: &Entity<Shell>, cx: &App) -> PopupMenu {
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
    let mut item = PopupMenuItem::element(move |_, cx| {
        let key = key.clone().map(|key| shortcut(&key));
        div()
            .flex()
            .flex_1()
            .justify_between()
            .gap_6()
            .child(shown.clone())
            .children(key.map(|key| div().text_color(cx.theme().muted_foreground).child(key)))
    })
    .accessibility_label(label)
    .checked(state.is_active(id))
    .disabled(!state.is_enabled(id));
    if let Some(icon) = command.and_then(|command| command.icon) {
        item = item.icon(Icon::new(icon));
    }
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

impl Shell {
    // Toolbar

    pub fn toolbar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shell = cx.entity();
        let menus = {
            let shell = shell.clone();
            Button::new("menu")
                .ghost()
                .small()
                .icon(IconName::Menu)
                .tooltip(tr("Menu"))
                .dropdown_menu(move |mut menu, window, cx| {
                    for (name, ids) in MENUS {
                        let shell = shell.clone();
                        menu = menu.submenu(tr(name), window, cx, move |menu, _, cx| {
                            let ids = ids.iter();
                            let menu = if *name == "Plugins" {
                                extensions::menu(menu, &shell, cx)
                            } else {
                                menu
                            };
                            ids.fold(menu, |menu, id| entry(menu, id, &shell, cx))
                        });
                    }
                    let recent = shell.read(cx).settings.recent.clone();
                    if !recent.is_empty() {
                        let shell = shell.clone();
                        let recent =
                            move |mut menu: PopupMenu,
                                  _: &mut Window,
                                  _: &mut Context<PopupMenu>| {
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
                        menu = menu.submenu(tr("Recent documents"), window, cx, recent);
                    }
                    menu
                })
        };
        let theme = cx.theme();
        let (bar, border) = (theme.secondary, theme.border);
        let separator = || div().w(px(1.0)).h(px(20.0)).mx_1().bg(border);
        let tools = self.settings.toolbar.iter().map(|id| {
            let mut plugins = self.plugin_commands();
            if let Some((own, command)) = plugins.find(|(own, _)| own == id) {
                let button = Button::new(own.clone()).ghost().small();
                let run = move |shell: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    shell.run(&own, window, cx);
                };
                return button
                    .label(command.label.clone())
                    .on_click(cx.listener(move |shell, _, window, cx| run(shell, window, cx)))
                    .into_any_element();
            }
            let Some(command) = commands::find(id) else {
                // Buttons of plugins that are switched off stay in the settings.
                let button = (id == "|").then(separator);
                return button.unwrap_or_else(div).into_any_element();
            };
            let button = Button::new(command.id).ghost().small();
            let button = match command.icon {
                Some(icon) => button.icon(icon),
                None => button.label(tr(command.label)),
            };
            let mut hint = tr(command.label).to_string();
            let changed = self.settings.keys.get(command.id).map(String::as_str);
            if let Some(key) = commands::keys(changed.unwrap_or(command.keys)).next() {
                hint = format!("{hint} ({})", shortcut(&key));
            }
            button
                .tooltip(hint)
                .when(self.is_active(command.id), ButtonVariants::primary)
                .when(!self.is_enabled(command.id), |button| button.opacity(0.4))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.run(command.id, window, cx);
                    // Shortcuts are only for the pages.
                    if shell.typing.is_none() {
                        window.focus(&shell.focus, cx);
                    }
                }))
                .into_any_element()
        });
        let tools: Vec<_> = tools.collect();
        let _ = window;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_0p5()
            .px_2()
            .py_1()
            .bg(bar)
            .border_b_1()
            .border_color(border)
            .child(menus)
            .children(tools)
            .child(separator())
            .children(self.style_bar(cx))
    }

    /// Color, width, and the like of the current tool.
    fn style_bar(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let tool = self.session.tool();
        let mut items = vec![];
        if matches!(tool, Tool::Hand | Tool::PdfText | Tool::VerticalSpace) {
            return items;
        }
        if tool != Tool::Eraser {
            let current = self.color();
            for (index, code) in self.settings.palette.iter().enumerate() {
                let Ok(value) = u32::from_str_radix(code.trim_start_matches('#'), 16) else {
                    continue;
                };
                let color = Color::hex(value);
                let ring = if color == current {
                    cx.theme().primary
                } else {
                    cx.theme().border
                };
                let swatch = div()
                    .id(("color", index))
                    .size_5()
                    .mx_0p5()
                    .rounded_full()
                    .border_2()
                    .border_color(ring)
                    .bg(opaque(color))
                    .cursor_pointer()
                    // Keeps the text field focused.
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.set_color(color, cx);
                        shell.panels.outdated = true;
                    }));
                items.push(swatch.into_any_element());
            }
            items.push(
                ColorPicker::new(&self.panels.color)
                    .small()
                    .into_any_element(),
            );
        }
        if tool != Tool::Text {
            let slider = div().w(px(110.0)).mx_2();
            items.push(
                slider
                    .child(Slider::new(&self.panels.width))
                    .into_any_element(),
            );
            let width = div().w(px(44.0)).text_xs();
            items.push(
                width
                    .child(format!("{:.2}", self.width()))
                    .into_any_element(),
            );
        }
        if let Some(look) = self.look() {
            items.push(self.font_bar(&look, cx).into_any_element());
        }
        if tool == Tool::Recognizer && handwriting::is_available() {
            items.push(self.recognizer_menu(cx).into_any_element());
        }
        if !matches!(tool, Tool::Text | Tool::Eraser) {
            let style = self.session.options.style(tool);
            let (filled, dashed) = (style.fill.is_some(), !style.dashes.is_empty());
            let fill = Button::new("fill")
                .ghost()
                .small()
                .label(tr("Fill"))
                .selected(filled)
                .on_click(cx.listener(move |shell, _, _, cx| {
                    let style = shell.session.options.style_mut(tool);
                    style.fill = if filled { None } else { Some(128) };
                    cx.notify();
                }));
            let shell = cx.entity();
            let dashes = Button::new("dashes")
                .ghost()
                .small()
                .label(tr("Dashes"))
                .selected(dashed)
                .dropdown_menu(move |mut menu, _, cx| {
                    let current = shell.read(cx).session.options.style(tool).dashes.clone();
                    let styles: [(SharedString, &[f64]); 4] = [
                        (tr("Solid"), &[]),
                        (tr("Dashed"), &[6.0, 3.0]),
                        (tr("Dotted"), &[0.5, 3.0]),
                        (tr("Dashed and dotted"), &[6.0, 3.0, 0.5, 3.0]),
                    ];
                    for (name, dashes) in styles {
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
                });
            items.push(fill.into_any_element());
            items.push(dashes.into_any_element());
        }
        items
    }

    fn set_font_size(&mut self, size: f64, cx: &mut Context<Self>) {
        // Shows the current size again if the new one makes no sense.
        let shown = self.panels.look.take();
        if size > 0.0 && shown.is_none_or(|look| look.size != size) {
            self.change_look(|look| look.size = size.clamp(1.0, 400.0), cx);
        }
        cx.notify();
    }

    /// Font and size of texts.
    fn font_bar(&self, look: &Look, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (family, bold, italic) = font_parts(&look.font);
        let size = look.size;
        let shell = cx.entity();
        let sizes = Button::new("font-sizes")
            .ghost()
            .small()
            .icon(IconName::ChevronDown)
            .tooltip(tr("Font size"))
            .dropdown_menu(move |mut menu, _, _| {
                for choice in FONT_SIZES.map(f64::from) {
                    let shell = shell.clone();
                    let item = PopupMenuItem::new(choice.to_string()).checked(choice == size);
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.set_font_size(choice, cx);
                            shell.continue_typing(window, cx);
                        });
                    }));
                }
                menu.scrollable(true).max_h(px(400.0))
            });
        let fields = div()
            .flex()
            .items_center()
            .gap_1()
            .capture_any_mouse_down(cx.listener(|shell, _, _, _| {
                shell.panels.styling = shell.typing.is_some();
            }))
            .child(
                div().w(px(190.0)).child(
                    Select::new(&self.panels.font)
                        .small()
                        .menu_width(px(280.0))
                        .placeholder(family.clone())
                        .search_placeholder(tr("Search fonts")),
                ),
            )
            .child(
                div()
                    .w(px(56.0))
                    .child(Input::new(&self.panels.font_size).small()),
            )
            .child(sizes);
        let style = |id: &'static str, icon, hint: SharedString, on: bool, new: String| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(hint)
                .when(on, ButtonVariants::primary)
                // Keeps the text field focused.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.change_look(|look| look.font.clone_from(&new), cx);
                }))
        };
        let (bolder, slanted) = (
            describe_font(&family, !bold, italic),
            describe_font(&family, bold, !italic),
        );
        div()
            .flex()
            .items_center()
            .gap_1()
            .ml_2()
            .child(fields)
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
        Button::new("recognize")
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

    /// Fills the fields for texts.
    fn update_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = self.look();
        let Some(new) = look.as_ref() else {
            self.panels.look = None;
            return;
        };
        if !self.panels.has_families {
            self.panels.has_families = true;
            let mut families: Vec<_> = GENERIC.map(SharedString::from).to_vec();
            families.extend(self.session.texts().families().into_iter().map(Into::into));
            self.panels.font.update(cx, |state, cx| {
                state.set_items(SearchableVec::new(families), window, cx);
            });
            self.panels.look = None;
        }
        if self.panels.look != look {
            let family = SharedString::from(font_parts(&new.font).0);
            self.panels.font.update(cx, |state, cx| {
                state.set_selected_value(&family, window, cx);
            });
            let size = ((new.size * 100.0).round() / 100.0).to_string();
            self.panels.font_size.update(cx, |state, cx| {
                state.set_value(size, window, cx);
            });
            self.panels.look = look;
        }
    }

    /// Brings the fields up to date with the document and the options.
    pub fn update_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.panels.outdated) {
            let (color, width) = (hsla_of(self.color()), self.width() as f32);
            self.panels
                .color
                .update(cx, |state, cx| state.set_value(color, window, cx));
            self.panels
                .width
                .update(cx, |state, cx| state.set_value(width, window, cx));
        }
        self.update_look(window, cx);
        self.update_values(window, cx);
        if self.settings.sidebar && self.panels.tab != Tab::Layers {
            self.draw_thumbnail(window, cx);
        }
    }

    // Sidebar

    /// Draws the picture of one page that needs it, the closest to the current one first.
    fn draw_thumbnail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panels.drawing.is_some() || self.session.is_busy() {
            return;
        }
        let editor = &self.session.editor;
        let current = self.current_page();
        let ids = editor.ids();
        let gone: Vec<_> = self.panels.thumbnails.keys().copied().collect();
        for id in gone.into_iter().filter(|id| !ids.contains(id)) {
            if let Some(thumbnail) = self.panels.thumbnails.remove(&id) {
                cx.drop_image(thumbnail.image, Some(window));
            }
        }
        let outdated = ids.iter().enumerate().filter(|(_, id)| {
            let thumbnail = self.panels.thumbnails.get(id);
            thumbnail.is_none_or(|t| t.revision != self.tiles.revision(**id))
        });
        let Some((index, id)) = outdated.min_by_key(|(index, _)| index.abs_diff(current)) else {
            return;
        };
        let (id, page) = (*id, editor.pages()[index].clone());
        let revision = self.tiles.revision(id);
        let fit = (THUMBNAIL.width / page.width as f32).min(THUMBNAIL.height / page.height as f32);
        let scale = fit * self.view.factor;
        let result = self
            .artist
            .draw(move |renderer| to_image(renderer.page(&page, scale)?));
        self.panels.drawing = Some(cx.spawn_in(window, async move |this, cx| {
            let image = result.recv().await.ok().flatten();
            // Leaves time for what matters more.
            let pause = std::time::Duration::from_millis(20);
            cx.background_executor().timer(pause).await;
            let _ = this.update_in(cx, |shell, window, cx| {
                // A page that cannot be drawn is not tried again until it changes.
                let image = image.unwrap_or_else(|| Arc::new(RenderImage::new(Vec::new())));
                let thumbnail = Thumbnail { revision, image };
                if let Some(old) = shell.panels.thumbnails.insert(id, thumbnail) {
                    cx.drop_image(old.image, Some(window));
                }
                shell.panels.drawing = None;
                cx.notify();
            });
        }));
    }

    pub fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tab = self.panels.tab;
        let mut tabs = vec![(Tab::Pages, tr("Pages")), (Tab::Layers, tr("Layers"))];
        let has_outline = !self.reading.outline.is_empty();
        if has_outline {
            tabs.push((Tab::Outline, tr("Contents")));
        }
        let tab = if tab == Tab::Outline && !has_outline {
            Tab::Pages
        } else {
            tab
        };
        let tabs = tabs.into_iter().enumerate().map(|(index, (own, name))| {
            Button::new(("tab", index))
                .ghost()
                .small()
                .label(name)
                .selected(tab == own)
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.panels.tab = own;
                    cx.notify();
                }))
        });
        let tabs: Vec<_> = tabs.collect();
        let content = match tab {
            Tab::Pages => self.page_list(cx).into_any_element(),
            Tab::Layers => self.layer_list(cx).into_any_element(),
            Tab::Outline => self.outline_list(cx).into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .w(px(200.0))
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(div().flex().gap_1().p_1().children(tabs))
            .child(div().flex().flex_col().flex_1().min_h_0().child(content))
    }

    fn page_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shell = cx.entity();
        let count = self.session.editor.pages().len();
        uniform_list("thumbnails", count, move |range, _, cx| {
            let state = shell.read(cx);
            let current = state.current_page();
            let theme = cx.theme();
            let items = range.filter_map(|index| {
                let id = state.session.editor.ids().get(index)?;
                let page = &state.session.editor.pages()[index];
                let fit = THUMBNAIL.width / page.width as f32;
                let fit = fit.min(THUMBNAIL.height / page.height as f32);
                let border = if index == current {
                    theme.primary
                } else {
                    theme.border
                };
                let image = state.panels.thumbnails.get(id);
                let image = image.filter(|thumbnail| thumbnail.image.frame_count() > 0);
                let image = image.map(|t| img(t.image.clone()).size_full());
                let shell = shell.clone();
                Some(
                    div()
                        .id(("page", index))
                        .h(px(THUMBNAIL.height + 30.0))
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(
                            div()
                                .w(px(page.width as f32 * fit))
                                .h(px(page.height as f32 * fit))
                                .border_1()
                                .border_color(border)
                                .bg(white())
                                .children(image),
                        )
                        .child(div().text_xs().child((index + 1).to_string()))
                        .on_click(move |_, _, cx| {
                            shell.update(cx, |shell, cx| shell.show_page(index, cx));
                        }),
                )
            });
            items.collect::<Vec<_>>()
        })
        .flex_1()
    }

    fn layer_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = self.current_page();
        let current = self.session.editor.layer(page);
        let layers = &self.session.editor.pages()[page].layers;
        let selected = cx.theme().accent;
        let rows = layers.iter().enumerate().rev().map(|(index, layer)| {
            let name = layer_name(layer, index);
            let visible = layer.visible;
            let icon = if visible {
                IconName::Eye
            } else {
                IconName::EyeOff
            };
            div()
                .id(("layer", index))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .cursor_pointer()
                .when(index == current, |row| row.bg(selected))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.finish_typing(cx);
                    shell.session.editor.select_layer(page, index);
                    cx.notify();
                }))
                .child(
                    Button::new(("visible", index))
                        .ghost()
                        .xsmall()
                        .icon(icon)
                        .tooltip(tr("Show or hide this layer"))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            shell.session.editor.show_layer(page, index, !visible);
                            shell.session.forget_missing();
                            cx.notify();
                        })),
                )
                .child(div().flex_1().truncate().child(name))
        });
        let rows: Vec<_> = rows.collect();
        let buttons = [
            "layer.add",
            "layer.rename",
            "layer.up",
            "layer.down",
            "layer.delete",
        ];
        let icons = [
            IconName::Plus,
            IconName::Pen,
            IconName::ChevronUp,
            IconName::ChevronDown,
            IconName::Trash,
        ];
        let buttons = buttons.into_iter().zip(icons).map(|(id, icon)| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(commands::label(id))
                .on_click(cx.listener(move |shell, _, window, cx| shell.run(id, window, cx)))
        });
        let buttons: Vec<_> = buttons.collect();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("layers")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(div().flex().p_1().children(buttons))
    }

    // Geometry

    /// Fields for the values of the constraints of the selected parts.
    fn update_values(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let constraints = self.session.constraints();
        let valued: Vec<_> = constraints
            .iter()
            .filter(|constraint| has_value(constraint.kind))
            .map(|constraint| (constraint.id, constraint.value))
            .collect();
        let known = |value: &Value| valued.iter().any(|(id, _)| *id == value.constraint);
        self.panels.values.retain(known);
        for (id, value) in valued {
            let text = format!("{:.2}", value);
            let field = self.panels.values.iter_mut();
            if let Some(field) = field.into_iter().find(|field| field.constraint == id) {
                if field.shown != value {
                    field.shown = value;
                    field
                        .input
                        .update(cx, |input, cx| input.set_value(text, window, cx));
                }
                continue;
            }
            let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
            let changes = cx.subscribe(&input, move |shell, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let text = input.read(cx).value().replace(',', ".");
                    shell.set_constraint(id, text.trim().parse().ok(), cx);
                }
            });
            self.panels.values.push(Value {
                constraint: id,
                input,
                shown: value,
                _changes: changes,
            });
        }
    }

    fn set_constraint(&mut self, id: ConstraintId, value: Option<f64>, cx: &mut Context<Self>) {
        let Some(field) = self.panels.values.iter_mut().find(|v| v.constraint == id) else {
            return;
        };
        // Leaving a field does not change what was rounded for it.
        if value.is_some_and(|value| (value - field.shown).abs() < 0.005) {
            return;
        }
        let shown = std::mem::replace(&mut field.shown, f64::NAN);
        let changed = value.is_some_and(|value| self.session.set_constraint(id, value));
        if !changed {
            self.status = tr_with("The constraint keeps the value {}", format!("{shown:.2}"));
        }
        cx.notify();
    }

    /// What can be done with the selected parts of a geometry object.
    pub fn inspector(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.session.tool() != Tool::EditGeometry {
            return None;
        }
        self.session.parts()?;
        let command = |id: &'static str| {
            Button::new(id)
                .outline()
                .xsmall()
                .label(commands::label(id))
                .on_click(cx.listener(move |shell, _, window, cx| shell.run(id, window, cx)))
        };
        let edit = [
            "geometry.weld",
            "geometry.detach",
            "geometry.fill",
            "geometry.divide",
            "geometry.transform",
        ];
        let depth = [
            "geometry.extrude",
            "geometry.closer",
            "geometry.deeper",
            "geometry.front",
            "geometry.top",
            "geometry.isometric",
        ];
        let edit: Vec<_> = edit.into_iter().map(command).collect();
        let depth: Vec<_> = depth.into_iter().map(command).collect();
        let possible = self.session.possible_constraints();
        let possible = possible.into_iter().map(|kind| {
            Button::new(SharedString::from(format!("add-{kind:?}")))
                .outline()
                .xsmall()
                .label(tr(name_of(kind)))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.constrain(kind, window, cx);
                }))
        });
        let possible: Vec<_> = possible.collect();
        let constraints = self.session.constraints().into_iter().map(|constraint| {
            let id = constraint.id;
            let field = self.panels.values.iter().find(|v| v.constraint == id);
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_1().child(tr(name_of(constraint.kind))))
                .children(field.map(|field| {
                    let input = NumberInput::new(&field.input).stepper(false).xsmall();
                    div().w(px(72.0)).child(input)
                }))
                .child(
                    Button::new(SharedString::from(format!("remove-{id:?}")))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Trash)
                        .tooltip(tr("Remove this constraint"))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.session.remove_constraint(id);
                            cx.notify();
                        })),
                )
        });
        let constraints: Vec<_> = constraints.collect();
        let heading = |text: SharedString| div().pt_2().font_weight(FontWeight::BOLD).child(text);
        let group = |buttons: Vec<Button>| div().flex().flex_wrap().gap_1().children(buttons);
        let panel = div()
            .id("inspector")
            .flex()
            .flex_col()
            .gap_1()
            .w(px(230.0))
            .h_full()
            .p_2()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(heading(tr("Selected geometry")))
            .child(group(edit))
            .child(heading(tr("Constraints")))
            .children(constraints)
            .child(group(possible))
            .child(heading(tr("Space")))
            .child(group(depth));
        Some(panel)
    }

    // The rest

    pub fn pages_with_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shell = cx.entity();
        self.canvas(cx).context_menu(move |menu, _, cx| {
            let state = shell.read(cx);
            if state.session.tool() == Tool::PdfText {
                let ids = [
                    "edit.copy",
                    "edit.select-all",
                    "|",
                    "text.highlight",
                    "text.underline",
                    "text.strike-through",
                ];
                let ids = ids.into_iter();
                return ids.fold(menu, |menu, id| entry(menu, id, &shell, cx));
            }
            let mut ids = vec!["edit.cut", "edit.copy", "edit.paste", "edit.duplicate"];
            if state.has_formula() {
                ids.splice(0..0, ["edit.formula", "|"]);
            }
            if state.can_play() {
                ids.splice(0..0, ["audio.play", "|"]);
            }
            ids.push("edit.delete");
            if state.session.parts().is_some() {
                ids.extend(["|", "geometry.weld", "geometry.detach", "geometry.fill"]);
                ids.extend(["geometry.divide", "geometry.transform"]);
            } else {
                ids.extend([
                    "|",
                    "edit.front",
                    "edit.forward",
                    "edit.backward",
                    "edit.back",
                ]);
                if state.can_read_ink() {
                    ids.extend(["|", "edit.to-text"]);
                }
                ids.extend(["|", "page.format"]);
            }
            let ids = ids.into_iter();
            ids.fold(menu, |menu, id| entry(menu, id, &shell, cx))
        })
    }

    /// The current layer, and a menu with all of them.
    fn layer_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = self.current_page();
        let current = self.session.editor.layer(page);
        let layers = &self.session.editor.pages()[page].layers;
        let name = layers.get(current).map(|layer| layer_name(layer, current));
        let shell = cx.entity();
        Button::new("layer-menu")
            .ghost()
            .xsmall()
            .icon(IconName::Layers)
            .label(name.unwrap_or_default())
            .dropdown_caret(true)
            .tooltip(tr("Current layer"))
            .dropdown_menu(move |mut menu, _, cx| {
                let state = shell.read(cx);
                let layers = state.session.editor.pages().get(page);
                let layers = layers.map_or(&[][..], |page| &page.layers);
                for (index, layer) in layers.iter().enumerate().rev() {
                    let shell = shell.clone();
                    let item = PopupMenuItem::new(layer_name(layer, index));
                    menu = menu.item(item.checked(index == current).on_click(move |_, _, cx| {
                        shell.update(cx, |shell, cx| {
                            shell.finish_typing(cx);
                            shell.session.editor.select_layer(page, index);
                            cx.notify();
                        });
                    }));
                }
                menu = menu.separator();
                let ids = ["layer.add", "layer.rename", "layer.up", "layer.down"];
                let menu = ids
                    .into_iter()
                    .fold(menu, |menu, id| entry(menu, id, &shell, cx));
                let menu = entry(menu, "layer.delete", &shell, cx).separator();
                entry(menu, "view.layers", &shell, cx)
            })
    }

    pub fn show_layers(&mut self, cx: &mut Context<Self>) {
        self.settings.sidebar = true;
        self.panels.tab = Tab::Layers;
        cx.notify();
    }

    pub fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pages = self.session.editor.pages().len();
        let page = self.current_page() + 1;
        let modified = if self.session.editor.is_modified() {
            "*"
        } else {
            ""
        };
        let theme = cx.theme();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .px_3()
            .py_0p5()
            .text_xs()
            .bg(theme.secondary)
            .border_t_1()
            .border_color(theme.border)
            .child(format!("{}{modified}", self.name()))
            .child(div().flex_1().truncate().child(self.status.clone()))
            .children(self.sound_state())
            .child(self.layer_menu(cx))
            .child(format!("{page} / {pages}"))
            .child(format!("{:.0}%", self.view.zoom * 100.0))
    }
}

fn layer_name(layer: &vertex_xopp::Layer, index: usize) -> SharedString {
    let name = layer.name.clone().map(SharedString::from);
    name.unwrap_or_else(|| tr_with("Layer {}", index + 1))
}

fn has_value(kind: ConstraintKind) -> bool {
    use ConstraintKind::{FixedAngle, FixedLength, Radius};
    matches!(kind, FixedLength | FixedAngle | Radius)
}

fn name_of(kind: ConstraintKind) -> &'static str {
    let found = CONSTRAINTS.iter().find(|(other, _)| *other == kind);
    found.map_or("", |(_, name)| name)
}

#[cfg(test)]
mod tests {
    // Not everything, as GPUI has another `test`.
    use super::{Color, color_of, hsla_of, shortcut};

    #[test]
    fn shortcuts_are_readable() {
        assert_eq!(shortcut("ctrl-shift-s"), "Ctrl+Shift+S");
        assert_eq!(shortcut("delete"), "Delete");
    }

    #[test]
    fn colors_survive_the_picker() {
        for value in [0x000000, 0x3333cc, 0xff8000, 0x123456, 0xffffff] {
            let color = Color::hex(value);
            assert_eq!(color_of(hsla_of(color)), color);
        }
    }
}
