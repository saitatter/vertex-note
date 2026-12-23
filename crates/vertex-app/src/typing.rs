// SPDX-License-Identifier: AGPL-3.0-or-later
//! The field that a text of a page is typed into.

use gpui::*;
use gpui_component::Sizable;
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use vertex_edit::Typing;

use crate::canvas::opaque;
use crate::shell::Shell;

const LINE_HEIGHT: f32 = 1.25;
/// What the smallest field has on its left.
const PADDING: f32 = 4.0;

pub struct Field {
    state: Entity<TextareaState>,
    _changes: Subscription,
}

impl Shell {
    pub fn start_typing(
        &mut self,
        page: usize,
        at: [f64; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Typing { text, .. }) = self.session.start_typing(page, at) else {
            return;
        };
        let content = text.text.clone();
        let state = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 500)
                .soft_wrap(false)
                .default_value(content)
        });
        let changes = cx.subscribe(&state, |shell, state, event: &InputEvent, cx| {
            // A field that was replaced may still report something.
            let current = shell.typing.as_ref().map(|field| &field.state);
            if current != Some(&state) {
                return;
            }
            match event {
                InputEvent::Change => {
                    let value = state.read(cx).value().to_string();
                    if let Some(text) = shell.session.typing_mut() {
                        text.text = value;
                    }
                    cx.notify();
                }
                InputEvent::Blur => shell.finish_typing(cx),
                _ => {}
            }
        });
        // Otherwise, the click moves the focus back to the pages.
        window.prevent_default();
        state.update(cx, |state, cx| state.focus(window, cx));
        self.typing = Some(Field {
            state,
            _changes: changes,
        });
        cx.notify();
    }

    pub fn finish_typing(&mut self, cx: &mut Context<Self>) {
        if self.typing.take().is_some() {
            self.session.finish_typing();
            cx.notify();
        }
    }

    pub fn typing_field(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let field = self.typing.as_ref()?;
        let Typing { page, text, .. } = self.session.typing()?;
        let page = self.session.editor.index_of(*page)?;
        let place = self.in_canvas(page, [text.x, text.y])?;
        let size = text.size as f32 * self.view.scale();
        // Only an estimate: enough for wide letters, and one more to come.
        let longest = text.text.lines().map(|line| line.chars().count()).max();
        let width = (longest.unwrap_or(0) as f32 + 4.0) * size * 0.75;
        Some(
            div()
                .absolute()
                .left(place.x - px(1.0 + PADDING))
                .top(place.y - px(1.0))
                .w(px(width.max(120.0)))
                .border_1()
                .border_color(rgb(crate::canvas::ACCENT))
                .on_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        window.focus(&shell.focus, cx);
                        shell.finish_typing(cx);
                        cx.stop_propagation();
                    }
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Textarea::new(&field.state)
                        .appearance(false)
                        .bordered(false)
                        .xsmall()
                        .font_family(text.font.clone())
                        .text_size(px(size))
                        .line_height(px(size * LINE_HEIGHT))
                        .text_color(opaque(text.color))
                        .p_0(),
                ),
        )
    }
}
