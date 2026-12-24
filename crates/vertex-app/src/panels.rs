// SPDX-License-Identifier: AGPL-3.0-or-later
//! Everything around the pages: menus, toolbar, sidebar, and status bar.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_component::input::{InputEvent, InputState, NumberInput};
use gpui_component::menu::ContextMenuExt;
use gpui_component::slider::{SliderEvent, SliderState, ValueMapping};
use gpui_component::{ActiveTheme, Sizable};
use gpui_kit_assets::IconName;
use vertex_edit::{CONSTRAINTS, PageId, Tool};
use vertex_geometry::{ConstraintId, ConstraintKind};
use vertex_xopp::Color;

use crate::canvas::opaque;
use crate::commands;
use crate::fonts::Fonts;
use crate::language::{tr, tr_with};
use crate::look::new_button;
use crate::pictures::picture;
use crate::shell::Shell;
use crate::tiles::to_image;
use crate::toolbar::{SMALL_PICTURE, entry, switched_on};

/// Size of the box around the picture of a page.
const THUMBNAIL: Size<f32> = Size {
    width: 150.0,
    height: 190.0,
};
const ZOOMS: std::ops::RangeInclusive<f32> = 0.1..=8.0;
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
    pub color: Entity<ColorPickerState>,
    pub width: Entity<SliderState>,
    pub fonts: Rc<Fonts>,
    _reading_fonts: Task<()>,
    /// The focus moves from a text to the dialog for its look.
    pub styling: bool,
    /// The commands that were used last, by their families in the toolbar.
    pub last: HashMap<&'static str, &'static str>,
    /// Number of the current page, and what it shows.
    pub page: Entity<InputState>,
    shown_page: usize,
    pub zoom: Entity<SliderState>,
    shown_zoom: f32,
    thumbnails: HashMap<PageId, Thumbnail>,
    drawing: Option<Task<()>>,
    values: Vec<Value>,
    _changes: [Subscription; 4],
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
        let page = cx.new(|cx| InputState::new(window, cx));
        let zoom = cx.new(|_| {
            SliderState::new()
                .min(*ZOOMS.start())
                .max(*ZOOMS.end())
                .step(0.01)
                .mapping(ValueMapping::Logarithmic)
        });
        let fonts = cx.background_spawn(async { Fonts::read() });
        let reading_fonts = cx.spawn(async move |this, cx| {
            let fonts = fonts.await;
            let _ = this.update(cx, |shell: &mut Shell, cx| {
                shell.panels.fonts = Rc::new(fonts);
                cx.notify();
            });
        });
        let changes = [
            cx.subscribe_in(&page, window, |shell, input, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let page = input.read(cx).value().trim().parse::<usize>();
                    if let Some(page) = page.ok().and_then(|page| page.checked_sub(1)) {
                        shell.show_page(page, cx);
                    }
                    shell.panels.shown_page = 0;
                    window.focus(&shell.focus, cx);
                }
            }),
            cx.subscribe(&zoom, |shell, _, event: &SliderEvent, cx| {
                let (SliderEvent::Change(zoom) | SliderEvent::Release(zoom)) = event;
                shell.zoom_to(zoom.end(), cx);
                shell.panels.shown_zoom = shell.view.zoom;
            }),
            cx.subscribe(&color, |shell, _, event: &ColorPickerEvent, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    shell.set_color(color_of(*color), cx);
                }
            }),
            cx.subscribe(&width, |shell, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(value) => shell.preview_width(f64::from(value.end()), cx),
                SliderEvent::Release(value) => shell.set_width(f64::from(value.end()), cx),
            }),
        ];
        Self {
            tab: Tab::Pages,
            outdated: true,
            color,
            width,
            fonts: Rc::default(),
            _reading_fonts: reading_fonts,
            styling: false,
            last: HashMap::new(),
            page,
            shown_page: 0,
            zoom,
            shown_zoom: 0.0,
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

impl Shell {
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
        let page = self.current_page() + 1;
        if self.panels.shown_page != page {
            self.panels.shown_page = page;
            self.panels.page.update(cx, |state, cx| {
                state.set_value(page.to_string(), window, cx);
            });
        }
        let zoom = self.view.zoom;
        if self.panels.shown_zoom != zoom {
            self.panels.shown_zoom = zoom;
            self.panels.zoom.update(cx, |state, cx| {
                state.set_value(zoom, window, cx);
            });
        }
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
        let has_outline = !self.reading.outline.is_empty();
        let tab = if tab == Tab::Outline && !has_outline {
            Tab::Pages
        } else {
            tab
        };
        let tabs = [
            (Tab::Pages, "sidebar.pages", tr("Pages")),
            (Tab::Layers, "sidebar.layers", tr("Layers")),
            (Tab::Outline, "sidebar.outline", tr("Contents")),
        ];
        let dark = cx.theme().is_dark();
        let tabs = tabs
            .into_iter()
            .filter(|(own, ..)| *own != Tab::Outline || has_outline);
        let tabs = tabs.map(|(own, id, name)| {
            new_button(id)
                .ghost()
                .size(px(32.0))
                .px_0()
                .children(picture(id, dark).map(|picture| img(picture).size(SMALL_PICTURE)))
                .tooltip(name)
                .when(tab == own, |button| switched_on(button, cx))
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
        let close = new_button("close-sidebar")
            .ghost()
            .small()
            .icon(IconName::X)
            .tooltip(tr("Close the sidebar"))
            .on_click(cx.listener(|shell, _, _, cx| shell.toggle_sidebar(cx)));
        let theme = cx.theme();
        let header = div()
            .flex()
            .items_center()
            .gap_1()
            .p_1()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.border)
            .children(tabs)
            .child(div().flex_1())
            .child(close);
        div()
            .flex()
            .flex_col()
            .w(px(200.0))
            .h_full()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border)
            .child(header)
            .child(div().flex().flex_col().flex_1().min_h_0().child(content))
    }

    /// Buttons below a list of the sidebar.
    fn list_buttons(
        &self,
        buttons: &[(&'static str, IconName)],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let buttons = buttons.iter().map(|(id, icon)| {
            let id = *id;
            new_button(SharedString::from(format!("list-{id}")))
                .ghost()
                .small()
                .icon(*icon)
                .tooltip(commands::label(id))
                .on_click(cx.listener(move |shell, _, window, cx| shell.run(id, window, cx)))
        });
        let buttons: Vec<_> = buttons.collect();
        div()
            .flex()
            .gap_1()
            .p_1()
            .bg(cx.theme().title_bar)
            .border_t_1()
            .border_color(cx.theme().border)
            .children(buttons)
    }

    fn page_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shell = cx.entity();
        let count = self.session.editor.pages().len();
        let list = uniform_list("thumbnails", count, move |range, _, cx| {
            let state = shell.read(cx);
            let current = state.current_page();
            let theme = cx.theme();
            let items = range.filter_map(|index| {
                let id = state.session.editor.ids().get(index)?;
                let page = &state.session.editor.pages()[index];
                let fit = THUMBNAIL.width / page.width as f32;
                let fit = fit.min(THUMBNAIL.height / page.height as f32);
                let border = if index == current {
                    theme.blue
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
                        .hover(|page| page.bg(theme.accent.opacity(0.5)))
                        .child(
                            div()
                                .w(px(page.width as f32 * fit))
                                .h(px(page.height as f32 * fit))
                                .border_2()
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
        });
        let buttons = [
            ("page.up", IconName::ChevronUp),
            ("page.down", IconName::ChevronDown),
            ("page.duplicate", IconName::Copy),
            ("page.delete", IconName::Trash),
        ];
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(list.flex_1())
            .child(self.list_buttons(&buttons, cx))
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
                .hover(|row| row.bg(selected.opacity(0.5)))
                .when(index == current, |row| row.bg(selected))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.finish_typing(cx);
                    shell.session.editor.select_layer(page, index);
                    cx.notify();
                }))
                .child(
                    new_button(("visible", index))
                        .ghost()
                        .xsmall()
                        .icon(icon)
                        .tooltip(tr("Show or hide this layer"))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            shell.show_layer(page, Some(index), !visible, cx);
                        })),
                )
                .child(div().flex_1().truncate().child(name))
        });
        let rows: Vec<_> = rows.collect();
        let buttons = [
            ("layer.add", IconName::Plus),
            ("layer.rename", IconName::Pen),
            ("layer.up", IconName::ChevronUp),
            ("layer.down", IconName::ChevronDown),
            ("layer.delete", IconName::Trash),
        ];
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
            .child(self.list_buttons(&buttons, cx))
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
            new_button(id)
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
            new_button(SharedString::from(format!("add-{kind:?}")))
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
                    new_button(SharedString::from(format!("remove-{id:?}")))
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

    /// `None` is the background.
    pub fn show_layer(
        &mut self,
        page: usize,
        layer: Option<usize>,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        match layer {
            Some(layer) => self.session.editor.show_layer(page, layer, visible),
            None => self.session.editor.show_background(page, visible),
        }
        self.session.forget_missing();
        cx.notify();
    }

    pub fn show_all_layers(&mut self, page: usize, visible: bool, cx: &mut Context<Self>) {
        let layers = self.session.editor.pages().get(page);
        for layer in 0..layers.map_or(0, |page| page.layers.len()) {
            self.show_layer(page, Some(layer), visible, cx);
        }
        self.show_layer(page, None, visible, cx);
    }

    pub fn show_layers(&mut self, cx: &mut Context<Self>) {
        self.settings.sidebar = true;
        self.panels.tab = Tab::Layers;
        cx.notify();
    }
}

pub fn layer_name(layer: &vertex_xopp::Layer, index: usize) -> SharedString {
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
    use super::{Color, color_of, hsla_of};

    #[test]
    fn colors_survive_the_picker() {
        for value in [0x000000, 0x3333cc, 0xff8000, 0x123456, 0xffffff] {
            let color = Color::hex(value);
            assert_eq!(color_of(hsla_of(color)), color);
        }
    }
}
