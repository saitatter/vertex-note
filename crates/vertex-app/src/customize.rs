// SPDX-License-Identifier: AGPL-3.0-or-later
//! Dialog for the shortcuts and the toolbar.

use std::collections::BTreeMap;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::button::ButtonVariants;
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, Disableable, Sizable};

use crate::commands::{self, COMMANDS};
use crate::language::{tr, tr_with};
use crate::look::new_button;
use crate::shell::Shell;
use crate::toolbar::{self, ROW, SEPARATOR, shortcut};

#[derive(Clone, Debug)]
struct Entry {
    id: String,
    label: SharedString,
    standard: String,
    /// Whether it can have a shortcut.
    is_command: bool,
}

/// What is being changed, without anything of the window.
#[derive(Clone, Debug, Default)]
struct Draft {
    entries: Vec<Entry>,
    /// Only what differs from the standard, like in the settings.
    keys: BTreeMap<String, String>,
    toolbar: Vec<String>,
    /// The toolbar unless it is changed.
    standard_toolbar: Vec<String>,
}

fn normalized(description: &str) -> Vec<String> {
    let keys = commands::keys(description).filter_map(|key| commands::keystroke(&key));
    keys.map(|key| commands::normalized(&key)).collect()
}

impl Draft {
    fn standard(&self, id: &str) -> Vec<String> {
        let entry = self.entries.iter().find(|entry| entry.id == id);
        entry.map_or(vec![], |entry| normalized(&entry.standard))
    }

    fn keys(&self, id: &str) -> Vec<String> {
        let changed = self.keys.get(id).map(|keys| normalized(keys));
        changed.unwrap_or_else(|| self.standard(id))
    }

    fn set(&mut self, id: &str, keys: &[String]) {
        if keys == self.standard(id) {
            self.keys.remove(id);
        } else {
            self.keys.insert(id.to_owned(), keys.join(" "));
        }
    }

    /// Takes the keys away from all other commands, whose names are returned.
    fn assign(&mut self, id: &str, keys: &[String]) -> Vec<SharedString> {
        let mut losers = vec![];
        let others: Vec<_> = self
            .entries
            .iter()
            .filter(|e| e.id != id)
            .cloned()
            .collect();
        for other in others {
            let mut own = self.keys(&other.id);
            let before = own.len();
            own.retain(|key| !keys.contains(key));
            if own.len() < before {
                self.set(&other.id, &own);
                losers.push(other.label);
            }
        }
        self.set(id, keys);
        losers
    }

    fn show(&mut self, id: &str, shown: bool) {
        self.toolbar.retain(|other| other != id);
        if shown {
            self.toolbar.push(id.to_owned());
        }
    }

    /// Returns where the button is afterwards.
    fn shift(&mut self, index: usize, by: isize) -> usize {
        match index.checked_add_signed(by) {
            Some(to) if to < self.toolbar.len() && index < self.toolbar.len() => {
                self.toolbar.swap(index, to);
                to
            }
            _ => index,
        }
    }
}

struct Customizer {
    draft: Draft,
    search: Entity<InputState>,
    /// Button of the toolbar.
    chosen: Option<usize>,
    /// Command that gets the next keys, which nobody else sees.
    waiting: Option<(String, Subscription)>,
    message: Option<SharedString>,
    _search: Subscription,
}

impl Customizer {
    fn new(draft: Draft, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search")));
        let subscription = cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            draft,
            search,
            chosen: None,
            waiting: None,
            message: None,
            _search: subscription,
        }
    }

    fn wait(&mut self, id: String, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let subscription = cx.intercept_keystrokes(move |event, _, cx| {
            let key = event.keystroke.clone();
            cx.stop_propagation();
            // Not from within the subscription that ends here.
            let this = this.clone();
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, cx| this.take(&key, cx));
            });
        });
        self.message = None;
        self.waiting = Some((id, subscription));
        cx.notify();
    }

    fn take(&mut self, key: &Keystroke, cx: &mut Context<Self>) {
        let modifiers = ["shift", "control", "alt", "platform", "function"];
        if modifiers.contains(&key.key.as_str()) {
            return;
        }
        let Some((id, _)) = self.waiting.take() else {
            return;
        };
        if key.key != "escape" {
            self.assign(&id, &[commands::normalized(key)]);
        }
        cx.notify();
    }

    fn assign(&mut self, id: &str, keys: &[String]) {
        let losers = self.draft.assign(id, keys);
        let losers = (!losers.is_empty()).then(|| losers.join(", "));
        self.message = losers.map(|names| tr_with("Taken away from: {}", names));
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let buttons = self.draft.toolbar.iter().enumerate().map(|(index, id)| {
            let button = new_button(("place", index)).ghost().small();
            let entry = self.draft.entries.iter().find(|entry| entry.id == *id);
            let button = match (entry, toolbar::group(id)) {
                _ if id == ROW => button.label(tr("New row")),
                (_, Some(group)) => button.label(tr(group)),
                (Some(entry), _) if commands::find(id).is_some() => {
                    toolbar::show_command(button, id, px(16.0), cx).tooltip(entry.label.clone())
                }
                (Some(entry), _) => button.label(entry.label.clone()),
                _ => button.label(id.clone()),
            };
            button
                .when(self.chosen == Some(index), ButtonVariants::primary)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chosen = Some(index);
                    cx.notify();
                }))
        });
        let buttons: Vec<_> = buttons.collect();
        div()
            .flex()
            .flex_wrap()
            .p_1()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .children(buttons)
    }

    fn arrangement(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let nothing = self.chosen.is_none();
        let shift = |id, label, by| {
            let button = new_button(id).small().label(tr(label)).disabled(nothing);
            button.on_click(cx.listener(move |this, _, _, cx| {
                this.chosen = this.chosen.map(|index| this.draft.shift(index, by));
                cx.notify();
            }))
        };
        let (left, right) = (shift("left", "Left", -1), shift("right", "Right", 1));
        let remove = new_button("remove").small().label(tr("Remove"));
        let remove = remove
            .disabled(nothing)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(index) = this.chosen.take()
                    && index < this.draft.toolbar.len()
                {
                    this.draft.toolbar.remove(index);
                }
                cx.notify();
            }));
        let insert = |id, label, what: &'static str| {
            let button = new_button(id).small().label(label);
            button.on_click(cx.listener(move |this, _, _, cx| {
                let end = this.draft.toolbar.len();
                let index = this.chosen.map_or(end, |index| (index + 1).min(end));
                this.draft.toolbar.insert(index, what.to_owned());
                this.chosen = Some(index);
                cx.notify();
            }))
        };
        let separator = insert("separator", tr("Add separator"), SEPARATOR);
        let row = insert("row", tr("Add row"), ROW);
        let standard = new_button("standard").small().label(tr("Standard"));
        let standard = standard.on_click(cx.listener(|this, _, _, cx| {
            this.draft.toolbar = this.draft.standard_toolbar.clone();
            this.chosen = None;
            cx.notify();
        }));
        let buttons = [left, right, remove, separator, row, standard];
        div().flex().flex_wrap().gap_1().children(buttons)
    }

    fn entry(&self, index: usize, entry: &Entry, cx: &mut Context<Self>) -> Div {
        let waiting = self.waiting.as_ref().is_some_and(|(id, _)| *id == entry.id);
        let keys = self.draft.keys(&entry.id);
        let text = if waiting {
            tr("Press the keys")
        } else if keys.is_empty() {
            "-".into()
        } else {
            let keys: Vec<_> = keys.iter().map(|key| shortcut(key)).collect();
            keys.join(", ").into()
        };
        let id = entry.id.clone();
        let change = new_button(("keys", index)).small().label(text);
        let change = change.when(waiting, ButtonVariants::primary);
        let change = change.on_click(cx.listener(move |this, _, _, cx| this.wait(id.clone(), cx)));

        let changed = self.draft.keys.contains_key(&entry.id);
        let (id, removes) = (entry.id.clone(), !changed);
        let label = if changed { "Standard" } else { "Remove" };
        let reset = new_button(("reset", index))
            .small()
            .ghost()
            .label(tr(label));
        let reset = reset.disabled(!changed && keys.is_empty());
        let reset = reset.on_click(cx.listener(move |this, _, _, cx| {
            this.waiting = None;
            let keys = if removes {
                vec![]
            } else {
                this.draft.standard(&id)
            };
            this.assign(&id, &keys);
            cx.notify();
        }));

        let id = entry.id.clone();
        let shown = Checkbox::new(("shown", index))
            .checked(self.draft.toolbar.contains(&id))
            .on_click(cx.listener(move |this, shown: &bool, _, cx| {
                this.draft.show(&id, *shown);
                this.chosen = None;
                cx.notify();
            }));
        let label = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(entry.label.clone());
        let row = div().flex().flex_none().items_center().gap_1();
        let row = row.child(shown).child(label);
        row.when(entry.is_command, |row| row.child(change).child(reset))
    }
}

impl Render for Customizer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wanted = self.search.read(cx).value().to_lowercase();
        let entries = self.draft.entries.iter().enumerate();
        let entries = entries.filter(|(_, entry)| entry.label.to_lowercase().contains(&wanted));
        let entries: Vec<_> = entries.map(|(index, e)| self.entry(index, e, cx)).collect();
        let muted = cx.theme().muted_foreground;
        let hint = tr("Checked commands are in the toolbar. Click a shortcut to change it.");
        let hint = self.message.clone().unwrap_or(hint);
        let list = div().id("commands").h(px(280.0)).overflow_y_scroll();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.toolbar(cx))
            .child(self.arrangement(cx))
            .child(Input::new(&self.search))
            .child(div().text_xs().text_color(muted).child(hint))
            .child(list.flex().flex_col().gap_1().pr_3().children(entries))
    }
}

impl Shell {
    pub fn customize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let own = COMMANDS.iter().map(|command| Entry {
            id: command.id.to_owned(),
            label: tr(command.label),
            standard: command.keys.to_owned(),
            is_command: true,
        });
        let parts = toolbar::parts().map(|(id, label)| Entry {
            id: id.to_owned(),
            label: tr(label),
            standard: String::new(),
            is_command: false,
        });
        let standard = self.settings.workspace.standard().iter();
        let mut draft = Draft {
            entries: parts.chain(own).collect(),
            keys: self.settings.keys.clone(),
            toolbar: self.settings.toolbar(),
            standard_toolbar: standard.map(|id| (*id).to_owned()).collect(),
        };
        for (id, command) in self.plugin_commands() {
            // Those of other commands count more.
            let mut standard = normalized(&command.keys);
            standard.retain(|key| {
                !draft
                    .entries
                    .iter()
                    .any(|e| draft.keys(&e.id).contains(key))
            });
            draft.entries.push(Entry {
                id,
                label: command.label.clone().into(),
                standard: standard.join(" "),
                is_command: true,
            });
        }
        let customizer = cx.new(|cx| Customizer::new(draft, window, cx));
        let shown = customizer.clone();
        self.ask(
            tr("Shortcuts and toolbar"),
            move |_| vec![shown.clone().into_any_element()],
            move |shell, window, cx| {
                let draft = customizer.read(cx).draft.clone();
                shell.settings.keys = draft.keys;
                shell.settings.set_toolbar(draft.toolbar);
                shell.apply_settings(window, cx);
                true
            },
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, Entry};

    fn draft() -> Draft {
        let entry = |(id, keys): (&str, &str)| Entry {
            id: id.to_owned(),
            label: id.to_uppercase().into(),
            standard: keys.to_owned(),
            is_command: true,
        };
        Draft {
            entries: [("a", "f2"), ("b", "f3 f4"), ("c", "")].map(entry).to_vec(),
            toolbar: ["a", "|", "b"].map(str::to_owned).to_vec(),
            ..Draft::default()
        }
    }

    #[test]
    fn keys_belong_to_one_command() {
        let mut draft = draft();
        assert_eq!(draft.assign("c", &["f3".into()]), ["B"]);
        assert_eq!(
            (draft.keys("b"), draft.keys("c")),
            (vec!["f4".into()], vec!["f3".into()])
        );
        assert!(draft.assign("a", &[]).is_empty());
        assert_eq!(draft.keys.get("a").map(String::as_str), Some(""));

        // The standard takes back what others got.
        let standard = draft.standard("b");
        assert_eq!(draft.assign("b", &standard), ["C"]);
        assert!(!draft.keys.contains_key("b") && draft.keys("c").is_empty());
    }

    #[test]
    fn the_toolbar_is_arranged() {
        let mut draft = draft();
        assert_eq!(draft.shift(2, -1), 1);
        assert_eq!(draft.toolbar, ["a", "b", "|"]);
        assert_eq!(
            (draft.shift(0, -1), draft.shift(2, 1), draft.shift(9, 1)),
            (0, 2, 9)
        );
        draft.show("c", true);
        draft.show("a", false);
        assert_eq!(draft.toolbar, ["b", "|", "c"]);
    }
}
