// SPDX-License-Identifier: AGPL-3.0-or-later
//! The fonts of the system, and the dialog that shows them.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::button::ButtonVariants;
use gpui_component::dialog::DialogFooter;
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::slider::{Slider, SliderEvent, SliderState, ValueMapping};
use gpui_component::{ActiveTheme, Icon, Sizable, WindowExt};
use gpui_kit_assets::IconName;
use vertex_render::{Face, TextRenderer};

use crate::canvas::NATURAL_SIZE;
use crate::language::tr;
use crate::look::new_button;
use crate::shell::Shell;
use crate::typing::Look;

/// Families that every system has.
const GENERIC: [&str; 3] = ["Sans", "Serif", "Mono"];
/// What the slider offers. Other sizes can be typed.
const SIZES: std::ops::RangeInclusive<f32> = 4.0..=200.0;
const LARGEST: f64 = 400.0;
const ROW: Pixels = px(44.0);

pub struct Fonts {
    faces: Vec<Face>,
    /// The families behind the generic names.
    generic: HashMap<&'static str, String>,
}

impl Default for Fonts {
    /// What is known before the fonts of the system were read.
    fn default() -> Self {
        let faces = GENERIC.iter().flat_map(|family| {
            [(400, false), (400, true), (700, false), (700, true)].map(|(weight, italic)| Face {
                family: (*family).to_owned(),
                weight,
                italic,
            })
        });
        Self {
            faces: faces.collect(),
            generic: HashMap::new(),
        }
    }
}

impl Fonts {
    /// Takes a moment.
    pub fn read() -> Self {
        let mut renderer = TextRenderer::new();
        let mut fonts = Self::default();
        fonts.faces.extend(renderer.faces());
        let generic = GENERIC.into_iter();
        let generic = generic.filter_map(|name| Some((name, renderer.family(name)?)));
        fonts.generic = generic.collect();
        fonts
    }

    pub fn face(&self, description: &str) -> Face {
        let known = self.faces.iter();
        let known = known
            .filter(|face| description.starts_with(&face.family))
            .find(|face| face.description() == description);
        known.cloned().unwrap_or_else(|| Face::parse(description))
    }

    /// The font for fields and buttons.
    pub fn typeface(&self, face: &Face) -> Font {
        let family = self.generic.get(face.family.as_str());
        let mut font = font(family.unwrap_or(&face.family).clone());
        font.weight = FontWeight(f32::from(face.weight));
        if face.italic {
            font.style = FontStyle::Italic;
        }
        font
    }

    /// Positions of the fonts whose names contain all words.
    fn search(&self, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        let faces = self.faces.iter().enumerate();
        let found = faces.filter(|(_, face)| {
            let name = face.name().to_lowercase();
            words.iter().all(|word| name.contains(word))
        });
        found.map(|(index, _)| index).collect()
    }
}

/// The content of the dialog.
struct Picker {
    fonts: Rc<Fonts>,
    found: Vec<usize>,
    face: Face,
    size: f64,
    search: Entity<InputState>,
    sample: Entity<TextareaState>,
    slider: Entity<SliderState>,
    number: Entity<InputState>,
    scroll: UniformListScrollHandle,
    _changes: [Subscription; 3],
}

fn written(size: f64) -> String {
    ((size * 100.0).round() / 100.0).to_string()
}

impl Picker {
    fn new(fonts: Rc<Fonts>, look: &Look, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let face = fonts.face(&look.font);
        let size = look.size;
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search fonts")));
        let text = tr("The wizard quickly jinxed the gnomes before they vaporized.");
        let sample = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 20)
                .soft_wrap(false)
                .default_value(text)
        });
        let slider = cx.new(|_| {
            SliderState::new()
                .min(*SIZES.start())
                .max(*SIZES.end())
                .step(1.0)
                .mapping(ValueMapping::Logarithmic)
                .default_value(size as f32)
        });
        let number = cx.new(|cx| InputState::new(window, cx).default_value(written(size)));
        let changes = [
            cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.found = this.fonts.search(&search.read(cx).value());
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            }),
            cx.subscribe_in(&slider, window, |this, _, event, window, cx| {
                let (SliderEvent::Change(size) | SliderEvent::Release(size)) = event;
                let size = f64::from(size.end()).round();
                if size != this.size.round() {
                    this.size = size;
                    this.show_number(window, cx);
                }
            }),
            cx.subscribe_in(&number, window, |this, number, event, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let size = number.read(cx).value().trim().replace(',', ".").parse();
                if let Some(size) = size.ok().filter(|size| (1.0..=LARGEST).contains(size)) {
                    this.size = size;
                    this.show_slider(window, cx);
                }
            }),
        ];
        let found = fonts.search("");
        let scroll = UniformListScrollHandle::new();
        if let Some(index) = fonts.faces.iter().position(|other| *other == face) {
            scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
        Self {
            fonts,
            found,
            face,
            size,
            search,
            sample,
            slider,
            number,
            scroll,
            _changes: changes,
        }
    }

    fn show_number(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = written(self.size);
        self.number
            .update(cx, |number, cx| number.set_value(size, window, cx));
        cx.notify();
    }

    fn show_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = self.size as f32;
        self.slider
            .update(cx, |slider, cx| slider.set_value(size, window, cx));
        cx.notify();
    }

    fn change_size(&mut self, by: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.size = (self.size + by).clamp(1.0, LARGEST);
        self.show_number(window, cx);
        self.show_slider(window, cx);
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let count = self.found.len();
        let rows = uniform_list("fonts", count, move |range, _, cx| {
            let state = this.read(cx);
            let (hover, chosen) = (cx.theme().accent, cx.theme().blue);
            let rows = range.filter_map(|row| {
                let index = *state.found.get(row)?;
                let face = &state.fonts.faces[index];
                let is_chosen = *face == state.face;
                let this = this.clone();
                Some(
                    div()
                        .id(("font", index))
                        .h(ROW)
                        .w_full()
                        .px_4()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .font(state.fonts.typeface(face))
                        .text_size(px(20.0))
                        .when(!is_chosen, |row| row.hover(|row| row.bg(hover)))
                        .when(is_chosen, |row| row.bg(chosen.opacity(0.3)))
                        .child(face.name())
                        .on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.face = this.fonts.faces[index].clone();
                                cx.notify();
                            });
                        }),
                )
            });
            rows.collect::<Vec<_>>()
        });
        rows.track_scroll(&self.scroll).size_full()
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = px(self.size as f32 * NATURAL_SIZE);
        let border = cx.theme().border;
        let field = move || {
            let field = div().border_1().border_color(border).rounded_md();
            field.overflow_hidden()
        };
        let step = |id: &'static str, icon, by: f64| {
            let button = new_button(id).outline().icon(icon);
            button.on_click(cx.listener(move |this, _, window, cx| {
                this.change_size(by, window, cx);
            }))
        };
        let steps = [
            step("smaller", IconName::Minus, -1.0),
            step("larger", IconName::Plus, 1.0),
        ];
        let search = Input::new(&self.search).prefix(Icon::new(IconName::Search).small());
        let sample = Textarea::new(&self.sample)
            .appearance(false)
            .bordered(false)
            .font(self.fonts.typeface(&self.face))
            .text_size(size)
            .line_height(size * 1.3)
            .p_0();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(search)
            .child(
                field()
                    .h(px(280.0))
                    .bg(cx.theme().sidebar)
                    .child(self.list(cx)),
            )
            .child(
                field()
                    .h(px(110.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .bg(cx.theme().sidebar)
                    .child(sample),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(tr("Size"))
                    .child(
                        div()
                            .flex_1()
                            .px_2()
                            .cursor_pointer()
                            .child(Slider::new(&self.slider)),
                    )
                    .child(div().w(px(64.0)).child(Input::new(&self.number)))
                    .children(steps),
            )
    }
}

impl Shell {
    pub fn choose_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The text that is being typed stays open.
        self.panels.styling = self.typing.is_some();
        let (fonts, look) = (self.panels.fonts.clone(), self.look());
        let picker = cx.new(|cx| Picker::new(fonts, &look, window, cx));
        let search = picker.read(cx).search.clone();
        let shell = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let accept = {
                let (shell, picker) = (shell.clone(), picker.clone());
                Rc::new(move |cx: &mut App| {
                    let picker = picker.read(cx);
                    let (font, size) = (picker.face.description(), picker.size);
                    shell.update(cx, |shell, cx| {
                        shell.change_look(
                            |look| {
                                look.font.clone_from(&font);
                                look.size = size;
                            },
                            cx,
                        );
                    });
                })
            };
            let click = accept.clone();
            let select = new_button("select").primary().label(tr("Select"));
            let select = select.on_click(move |_, window, cx| {
                click(cx);
                window.close_dialog(cx);
            });
            let cancel = new_button("cancel").label(tr("Cancel"));
            let cancel = cancel.on_click(|_, window, cx| window.close_dialog(cx));
            dialog
                .title(tr("Choose font"))
                .width(px(480.0))
                .on_ok(move |_, _, cx| {
                    accept(cx);
                    true
                })
                .child(picker.clone())
                .footer(DialogFooter::new().child(cancel).child(select))
        });
        // Not before, as the dialog gives the focus back to what had it when it was opened.
        search.update(cx, |search, cx| search.focus(window, cx));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Not everything, as GPUI has another `test`.
    use super::Fonts;
    use gpui::{FontStyle, FontWeight};

    #[test]
    fn fonts_are_found() {
        let fonts = Fonts::read();
        let names = |query: &str| -> Vec<String> {
            let found = fonts.search(query).into_iter();
            found.map(|index| fonts.faces[index].name()).collect()
        };
        assert_eq!(names("sans bold")[..2], ["Sans Bold", "Sans Bold Italic"]);
        assert_eq!(names("").len(), fonts.faces.len());
        assert!(names("no such font").is_empty());

        // The generic names stand for a font that exists.
        let sans = fonts.typeface(&fonts.face("Sans Bold Italic"));
        assert!(fonts.faces.iter().any(|f| f.family == sans.family.as_ref()));
        assert_ne!(sans.family.as_ref(), "Sans");
        assert_eq!(
            (sans.weight, sans.style),
            (FontWeight::BOLD, FontStyle::Italic)
        );
    }
}
