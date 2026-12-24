// SPDX-License-Identifier: AGPL-3.0-or-later
//! Everything around the pages: menus, toolbar, sidebar, and status bar.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_component::input::{InputEvent, InputState, NumberInput};
use gpui_component::menu::ContextMenuExt;
use gpui_component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_component::slider::{SliderEvent, SliderState, ValueMapping};
use gpui_component::{ActiveTheme, Selectable, Sizable};
use gpui_kit_assets::IconName;
use vertex_edit::{CONSTRAINTS, PageId, Tool};
use vertex_geometry::{ConstraintId, ConstraintKind};
use vertex_render::{TextRenderer, describe_font, font_parts};
use vertex_xopp::Color;

use crate::canvas::opaque;
use crate::commands;
use crate::language::{tr, tr_with};
use crate::shell::Shell;
use crate::tiles::to_image;
use crate::toolbar::entry;
use crate::typing::Look;

/// Size of the box around the picture of a page.
const THUMBNAIL: Size<f32> = Size {
    width: 150.0,
    height: 190.0,
};
/// Families that every system has.
const GENERIC: [&str; 3] = ["Sans", "Serif", "Mono"];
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
    pub font: Entity<SelectState<SearchableVec<SharedString>>>,
    /// Reads the names of the fonts.
    _families: Task<()>,
    pub font_size: Entity<InputState>,
    /// What the fields for texts show.
    pub look: Option<Look>,
    /// The focus moves from a text to the fields for its look.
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
    _changes: [Subscription; 7],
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
        let page = cx.new(|cx| InputState::new(window, cx));
        let zoom = cx.new(|_| {
            SliderState::new()
                .min(*ZOOMS.start())
                .max(*ZOOMS.end())
                .step(0.01)
                .mapping(ValueMapping::Logarithmic)
        });
        let families = cx.background_spawn(async { TextRenderer::new().families() });
        let families = cx.spawn_in(window, async move |this, cx| {
            let found = families.await.into_iter().map(SharedString::from);
            let families = GENERIC.map(SharedString::from).into_iter().chain(found);
            let families = SearchableVec::new(families.collect::<Vec<_>>());
            let _ = this.update_in(cx, |shell, window, cx| {
                let font = &shell.panels.font;
                font.update(cx, |state, cx| state.set_items(families, window, cx));
                shell.panels.look = None;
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
            _families: families,
            font_size,
            look: None,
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
    /// Fills the fields for texts.
    fn update_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = self.look();
        if self.panels.look.as_ref() != Some(&look) {
            let family = SharedString::from(font_parts(&look.font).0);
            self.panels.font.update(cx, |state, cx| {
                state.set_selected_value(&family, window, cx);
            });
            let size = ((look.size * 100.0).round() / 100.0).to_string();
            self.panels.font_size.update(cx, |state, cx| {
                state.set_value(size, window, cx);
            });
            self.panels.look = Some(look);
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
