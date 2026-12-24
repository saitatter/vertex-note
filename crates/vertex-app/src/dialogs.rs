// SPDX-License-Identifier: AGPL-3.0-or-later
//! Windows that ask for something.

use std::rc::Rc;

use gpui::*;
use gpui_component::WindowExt;
use gpui_component::button::ButtonVariants;
use gpui_component::dialog::DialogFooter;
use gpui_component::input::{Input, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use vertex_xopp::{Background, Color, PaperStyle};

use crate::language::{LANGUAGES, tr, tr_with};
use crate::look::new_button;
use crate::settings::{Theme, Touch};
use crate::shell::Shell;

/// Millimeters per page unit.
const MILLIMETER: f64 = 25.4 / 72.0;
const MAX_PAGE: f64 = 5000.0;

type Accept = dyn Fn(&mut Window, &mut App) -> bool;

/// Something to choose from.
#[derive(Clone)]
pub struct Choice {
    id: &'static str,
    names: Rc<[SharedString]>,
    selected: Entity<usize>,
}

impl Choice {
    pub fn new(
        id: &'static str,
        names: impl IntoIterator<Item = SharedString>,
        selected: Option<usize>,
        cx: &mut App,
    ) -> Self {
        Self {
            id,
            names: names.into_iter().collect(),
            selected: cx.new(|_| selected.unwrap_or(0)),
        }
    }

    pub fn get(&self, cx: &App) -> usize {
        *self.selected.read(cx)
    }

    pub fn button(&self, cx: &App) -> impl IntoElement + use<> {
        let choice = self.clone();
        let current = self.names.get(self.get(cx)).cloned().unwrap_or_default();
        let button = new_button(self.id).label(current).dropdown_caret(true);
        button.dropdown_menu(move |mut menu, _, cx| {
            let current = choice.get(cx);
            for (index, name) in choice.names.iter().enumerate() {
                let selected = choice.selected.clone();
                let item = PopupMenuItem::new(name.clone()).checked(index == current);
                menu = menu.item(item.on_click(move |_, window, cx| {
                    selected.update(cx, |selected, _| *selected = index);
                    window.refresh();
                }));
            }
            menu
        })
    }
}

pub fn row(label: SharedString, field: impl IntoElement) -> Div {
    let label = div().w(px(170.0)).child(label);
    let field = div().flex_1().child(field);
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(label)
        .child(field)
}

pub fn number(input: &Entity<InputState>, cx: &App) -> Option<f64> {
    let text = input.read(cx).value().replace(',', ".");
    let number = text.trim().parse::<f64>().ok();
    number.filter(|number| number.is_finite())
}

impl Shell {
    pub fn input(
        value: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let value = value.into();
        cx.new(|cx| InputState::new(window, cx).default_value(value))
    }

    /// Shows a dialog. It stays open if `accept` does not return true.
    pub fn ask(
        &mut self,
        title: SharedString,
        content: impl Fn(&App) -> Vec<AnyElement> + 'static,
        accept: impl Fn(&mut Self, &mut Window, &mut Context<Self>) -> bool + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_typing(cx);
        let shell = cx.entity();
        let accept = Rc::new(accept);
        window.open_dialog(cx, move |dialog, _, cx| {
            let (shell, accept) = (shell.clone(), accept.clone());
            let accept: Rc<Accept> =
                Rc::new(move |window, cx| shell.update(cx, |shell, cx| accept(shell, window, cx)));
            let click = accept.clone();
            let cancel = new_button("cancel").label(tr("Cancel"));
            let cancel = cancel.on_click(|_, window, cx| window.close_dialog(cx));
            let ok = new_button("ok").primary().label(tr("OK"));
            let ok = ok.on_click(move |_, window, cx| {
                if click(window, cx) {
                    window.close_dialog(cx);
                }
            });
            let rows = div().flex().flex_col().gap_2().children(content(cx));
            dialog
                .title(title.clone())
                .width(px(460.0))
                .on_ok(move |_, window, cx| accept(window, cx))
                .child(rows)
                .footer(DialogFooter::new().child(cancel).child(ok))
        });
    }

    pub fn ask_for_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = Self::input((self.current_page() + 1).to_string(), window, cx);
        input.update(cx, |input, cx| input.focus(window, cx));
        let field = input.clone();
        self.ask(
            tr("Go to page"),
            move |_| vec![Input::new(&field).into_any_element()],
            move |shell, _, cx| {
                let page = number(&input, cx).filter(|page| *page >= 1.0);
                if let Some(page) = page {
                    shell.show_page(page as usize - 1, cx);
                }
                page.is_some()
            },
            window,
            cx,
        );
    }

    pub fn rename_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.current_page();
        let layer = self.session.editor.layer(page);
        let name = self.session.editor.pages()[page].layers.get(layer);
        let name = name.and_then(|layer| layer.name.clone());
        let input = Self::input(name.unwrap_or_default(), window, cx);
        let field = input.clone();
        self.ask(
            tr("Rename layer"),
            move |_| vec![Input::new(&field).into_any_element()],
            move |shell, _, cx| {
                let name = input.read(cx).value().trim().to_owned();
                let name = (!name.is_empty()).then_some(name);
                shell.session.editor.rename_layer(page, layer, name);
                cx.notify();
                true
            },
            window,
            cx,
        );
    }

    pub fn ask_for_transform(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scale = Self::input("100", window, cx);
        let angle = Self::input("0", window, cx);
        let fields = (scale.clone(), angle.clone());
        self.ask(
            tr("Scale and rotate exactly"),
            move |_| {
                vec![
                    row(tr("Scale in percent"), Input::new(&fields.0)).into_any_element(),
                    row(tr("Angle in degrees"), Input::new(&fields.1)).into_any_element(),
                ]
            },
            move |shell, _, cx| {
                let scale = number(&scale, cx).filter(|scale| *scale > 0.0);
                let (Some(scale), Some(angle)) = (scale, number(&angle, cx)) else {
                    return false;
                };
                shell.session.transform_parts(scale / 100.0, angle);
                cx.notify();
                true
            },
            window,
            cx,
        );
    }

    pub fn show_page_format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.current_page();
        let page = &self.session.editor.pages()[index];
        let styles = [
            (PaperStyle::Plain, tr("Plain")),
            (PaperStyle::Ruled, tr("Ruled")),
            (PaperStyle::Lined, tr("Lined with margin")),
            (PaperStyle::Staves, tr("Staves")),
            (PaperStyle::Graph, tr("Graph")),
            (PaperStyle::Dotted, tr("Dotted")),
            (PaperStyle::IsoDotted, tr("Isometric dots")),
            (PaperStyle::IsoGraph, tr("Isometric graph")),
        ];
        let millimeters = |length: f64| format!("{:.1}", length * MILLIMETER);
        let (width, height) = (page.width, page.height);
        // Backgrounds from files are not replaced here.
        let solid = match &page.background {
            Background::Solid { color, style, .. } => {
                let selected = styles.iter().position(|(other, _)| other == style);
                let code = format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b);
                Some((selected, code))
            }
            _ => None,
        };
        let names = styles.clone().map(|(_, name)| name);
        let solid = solid.map(|(selected, code)| {
            let style = Choice::new("paper", names, selected, cx);
            (style, Self::input(code, window, cx))
        });
        let sizes = [
            Self::input(millimeters(width), window, cx),
            Self::input(millimeters(height), window, cx),
        ];
        let scopes = [tr("This page"), tr("All pages")];
        let scope = Choice::new("scope", scopes, Some(0), cx);
        let fields = (sizes.clone(), solid.clone(), scope.clone());
        self.ask(
            tr("Page format and background"),
            move |cx| {
                let ([width, height], solid, scope) = &fields;
                let mut rows = vec![
                    row(tr("Width in millimeters"), Input::new(width)),
                    row(tr("Height in millimeters"), Input::new(height)),
                ];
                if let Some((style, color)) = solid {
                    rows.push(row(tr("Background"), style.button(cx)));
                    rows.push(row(tr("Color"), Input::new(color)));
                }
                rows.push(row(tr("Apply to"), scope.button(cx)));
                rows.into_iter().map(Div::into_any_element).collect()
            },
            move |shell, _, cx| {
                let old = [width, height];
                let mut size = old;
                for (axis, input) in sizes.iter().enumerate() {
                    let Some(value) = number(input, cx) else {
                        return false;
                    };
                    // Keeps sizes exact that were only rounded for display.
                    if format!("{value:.1}") != millimeters(old[axis]) {
                        size[axis] = value / MILLIMETER;
                    }
                    if !(10.0..=MAX_PAGE).contains(&size[axis]) {
                        return false;
                    }
                }
                let mut paper = None;
                if let Some((style, color)) = &solid {
                    let code = color.read(cx).value();
                    let code = code.trim().trim_start_matches('#').to_owned();
                    let Some(color) = u32::from_str_radix(&code, 16)
                        .ok()
                        .filter(|_| code.len() == 6)
                    else {
                        return false;
                    };
                    paper = Some((styles[style.get(cx)].0, Color::hex(color)));
                }
                let all = scope.get(cx) == 1;
                let count = shell.session.editor.pages().len();
                let pages = if all { 0..count } else { index..index + 1 };
                shell.session.editor.begin_group();
                for page in pages {
                    shell
                        .session
                        .editor
                        .edit_page(page, "Change page format", |page| {
                            // Pages of PDFs and images keep their size when others are changed.
                            if all && !matches!(page.background, Background::Solid { .. }) {
                                return;
                            }
                            [page.width, page.height] = size;
                            if let (
                                Some((new, tint)),
                                Background::Solid {
                                    color,
                                    style,
                                    config,
                                },
                            ) = (paper, &mut page.background)
                            {
                                if *style != new {
                                    config.clear();
                                }
                                (*style, *color) = (new, tint);
                            }
                        });
                }
                shell.session.editor.end_group();
                cx.notify();
                true
            },
            window,
            cx,
        );
    }

    pub fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = &self.settings;
        let languages: Vec<_> = LANGUAGES.iter().map(|(code, ..)| *code).collect();
        let language = settings.language.as_deref();
        let language = languages.iter().position(|code| Some(*code) == language);
        let names = LANGUAGES.iter().map(|(_, name, _)| (*name).into());
        let names = std::iter::once(tr("Language of the system")).chain(names);
        let language = language.map_or(0, |index| index + 1);
        let themes = [Theme::System, Theme::Light, Theme::Dark];
        let theme = themes.iter().position(|theme| *theme == settings.theme);
        let touches = [Touch::Move, Touch::Write, Touch::Ignore];
        let touch = touches.iter().position(|touch| *touch == settings.touch);
        let (interval, latex) = (settings.backup_interval, settings.latex.clone());
        let palette = settings.palette.join(" ");
        let grid = self.session.options.grid;

        let language = Choice::new("language", names, Some(language), cx);
        let names = [tr("Theme of the system"), tr("Light"), tr("Dark")];
        let theme = Choice::new("theme", names, theme, cx);
        let names = [tr("Moves the page"), tr("Writes"), tr("Does nothing")];
        let touch = Choice::new("touch", names, touch, cx);
        let names = [tr("No"), tr("Yes")];
        let updates = usize::from(self.settings.check_updates);
        let updates = Choice::new("updates", names, Some(updates), cx);
        let interval = Self::input(interval.to_string(), window, cx);
        let latex = Self::input(latex, window, cx);
        let recordings = self.settings.recordings.as_deref();
        let recordings = recordings.map(|folder| folder.display().to_string());
        let recordings = Self::input(recordings.unwrap_or_default(), window, cx);
        let standard = crate::settings::recordings_directory();
        let standard = standard.map(|folder| folder.display().to_string());
        recordings.update(cx, |input, cx| {
            input.set_placeholder(standard.unwrap_or_default(), window, cx);
        });
        let palette = Self::input(palette, window, cx);
        let grid = Self::input(format!("{:.2}", grid * MILLIMETER), window, cx);
        let choices = [language, theme, touch, updates];
        let inputs = [interval, grid, palette, recordings, latex];
        let fields = (choices.clone(), inputs.clone());
        self.ask(
            tr("Settings"),
            move |cx| {
                let ([language, theme, touch, updates], inputs) = &fields;
                let [interval, grid, palette, recordings, latex] = inputs;
                let rows = [
                    row(tr("Language"), language.button(cx)),
                    row(tr("Theme"), theme.button(cx)),
                    row(tr("One finger"), touch.button(cx)),
                    row(tr("Seconds between backups"), Input::new(interval)),
                    row(tr("Grid in millimeters"), Input::new(grid)),
                    row(tr("Colors of the toolbar"), Input::new(palette)),
                    row(tr("Folder of recordings"), Input::new(recordings)),
                    row(tr("LaTeX command"), Input::new(latex)),
                    row(tr("Look for updates at startup"), updates.button(cx)),
                ];
                rows.map(Div::into_any_element).into()
            },
            move |shell, window, cx| {
                let [language, theme, touch, updates] = &choices;
                let [interval, grid, palette, recordings, latex] = &inputs;
                let interval = number(interval, cx).filter(|seconds| *seconds >= 1.0);
                let grid = number(grid, cx).filter(|grid| *grid > 0.0);
                let (Some(interval), Some(grid)) = (interval, grid) else {
                    return false;
                };
                let palette = palette.read(cx).value();
                let palette: Vec<_> = palette.split_whitespace().map(str::to_owned).collect();
                let valid = |code: &String| {
                    let digits = code.strip_prefix('#').unwrap_or_default();
                    digits.len() == 6 && u32::from_str_radix(digits, 16).is_ok()
                };
                if !palette.iter().all(valid) {
                    return false;
                }
                let language = language.get(cx).checked_sub(1);
                let settings = &mut shell.settings;
                settings.language = language.map(|index| languages[index].to_owned());
                settings.theme = themes[theme.get(cx)];
                settings.touch = touches[touch.get(cx)];
                settings.check_updates = updates.get(cx) == 1;
                settings.backup_interval = interval as u64;
                settings.palette = palette;
                let folder = recordings.read(cx).value().trim().to_owned();
                settings.recordings = (!folder.is_empty()).then(|| folder.into());
                settings.latex = latex.read(cx).value().to_string();
                shell.session.options.grid = grid / MILLIMETER;
                shell.apply_settings(window, cx);
                true
            },
            window,
            cx,
        );
    }

    pub fn show_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.open_alert_dialog(cx, |alert, _, _| {
            let version = tr_with("Version {}", env!("CARGO_PKG_VERSION"));
            let origin = tr("Handwritten notes with precise geometry, based on Xournal++");
            let license =
                tr("Free software under the GNU Affero General Public License 3 or later");
            alert
                .title("VertexNote")
                .description(format!("{version}\n{origin}\n{license}"))
        });
    }
}
