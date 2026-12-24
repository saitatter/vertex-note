// SPDX-License-Identifier: AGPL-3.0-or-later
//! Plugins: which are switched on, and doing what they ask for.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use gpui::*;
use gpui_component::ActiveTheme;
use gpui_component::checkbox::Checkbox;
use gpui_component::input::Input;
use gpui_component::menu::{PopupMenu, PopupMenuItem};
use gpui_component::notification::Notification;
use vertex_plugin::{Action, Command, Context as View, Field, Found, Plugin, PluginError};

use crate::commands;
use crate::dialogs::row;
use crate::language::{tr, tr_with};
use crate::settings;
use crate::shell::Shell;

const PREFIX: &str = "plugin.";

struct Loaded {
    id: String,
    name: String,
    plugin: Arc<Mutex<Plugin>>,
    commands: Vec<Command>,
}

#[derive(Default)]
pub struct Extensions {
    loaded: Vec<Loaded>,
    loading: Option<Task<()>>,
    /// Only one of them runs at a time.
    running: Option<Task<()>>,
}

/// Everything that can be switched on. Plugins of the user replace those with the same name.
fn available() -> (Vec<Found>, Vec<(PathBuf, PluginError)>) {
    let folder = settings::plugin_directory();
    let search = |folder: PathBuf| vertex_plugin::search(&folder);
    let (mut found, broken) = folder.map(search).unwrap_or_default();
    for plugin in vertex_plugin::builtin() {
        if !found.iter().any(|other| other.id == plugin.id) {
            found.push(plugin);
        }
    }
    found.sort_by_key(|plugin| plugin.manifest.name.to_lowercase());
    (found, broken)
}

fn load(found: &Found) -> Result<Loaded, PluginError> {
    let plugin = Plugin::load(&found.id, &found.script()?)?;
    Ok(Loaded {
        id: found.id.clone(),
        name: found.manifest.name.clone(),
        commands: plugin.commands(),
        plugin: Arc::new(Mutex::new(plugin)),
    })
}

/// Commands that decide about whole documents, the microphone, or the application are left to the user.
fn may_run(id: &str) -> bool {
    let denied = ["file.", "audio.", "plugins.", "help."];
    commands::find(id).is_some() && !denied.iter().any(|kind| id.starts_with(kind))
}

impl Shell {
    pub fn load_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.settings.plugins.clone();
        if wanted.is_empty() {
            self.extensions = Extensions::default();
            return self.bind_keys();
        }
        let task = cx.background_executor().spawn(async move {
            let (found, _) = available();
            let wanted = found.iter().filter(|found| wanted.contains(&found.id));
            let results = wanted.map(|found| (found.manifest.name.clone(), load(found)));
            results.collect::<Vec<_>>()
        });
        self.extensions.loading = Some(cx.spawn_in(window, async move |this, cx| {
            let results = task.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.extensions.loaded.clear();
                for (name, result) in results {
                    match result {
                        Ok(loaded) => shell.extensions.loaded.push(loaded),
                        Err(error) => shell.show_plugin_error(&name, &error, window, cx),
                    }
                }
                shell.bind_keys();
                cx.notify();
            });
        }));
    }

    fn show_plugin_error(
        &mut self,
        name: &str,
        error: &PluginError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = tr_with("The plugin {} failed", name);
        self.show_error(format!("{message}\n{error}"), window, cx);
    }

    /// Ids and labels of all commands of plugins, and their shortcuts.
    pub fn plugin_commands(&self) -> impl Iterator<Item = (String, &Command)> {
        self.extensions.loaded.iter().flat_map(|loaded| {
            let commands = loaded.commands.iter();
            commands.map(|command| (format!("{PREFIX}{}.{}", loaded.id, command.id), command))
        })
    }

    fn view_for_plugins(&self) -> View {
        let chosen = self.session.chosen();
        View {
            pages: self.session.editor.pages().to_vec(),
            page: self.current_page(),
            selection: chosen.map_or(vec![], |chosen| chosen.selection.elements.clone()),
        }
    }

    pub fn run_plugin(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((plugin, command)) = id.strip_prefix(PREFIX).and_then(|id| id.rsplit_once('.'))
        else {
            return;
        };
        let command = command.to_owned();
        self.call_plugin(plugin, window, cx, move |plugin, view| {
            plugin.run(&command, view)
        });
    }

    fn call_plugin(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        call: impl FnOnce(&Plugin, View) -> Result<Vec<Action>, PluginError> + Send + 'static,
    ) {
        if self.extensions.running.is_some() || self.session.is_busy() {
            return;
        }
        let Some(loaded) = self.extensions.loaded.iter().find(|loaded| loaded.id == id) else {
            return;
        };
        let (id, name) = (loaded.id.clone(), loaded.name.clone());
        let plugin = loaded.plugin.clone();
        self.finish_typing(cx);
        let revision = self.session.editor.revision();
        let view = self.view_for_plugins();
        let result = cx.background_executor().spawn(async move {
            let plugin = plugin.lock().unwrap_or_else(PoisonError::into_inner);
            call(&plugin, view)
        });
        self.extensions.running = Some(cx.spawn_in(window, async move |this, cx| {
            let result = result.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.extensions.running = None;
                match result {
                    // What the plugin knows is outdated.
                    Ok(_) if shell.session.editor.revision() != revision => {
                        shell.status = tr("The page was changed while the plugin ran");
                    }
                    Ok(actions) => shell.follow(&id, actions, window, cx),
                    Err(error) => shell.show_plugin_error(&name, &error, window, cx),
                }
                cx.notify();
            });
        }));
    }

    /// Does what a plugin wants, in a single step for undoing.
    fn follow(
        &mut self,
        plugin: &str,
        actions: Vec<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.current_page();
        let mut later = vec![];
        self.session.editor.begin_group();
        for action in actions {
            match action {
                Action::Add(elements) => self.session.paste(page, None, elements),
                Action::DeleteSelection => {
                    self.session.delete_chosen();
                }
                Action::ReplaceSelection(elements) => {
                    let Some(chosen) = self.session.chosen() else {
                        continue;
                    };
                    let selection = chosen.selection.clone();
                    if elements.len() == selection.elements.len() {
                        // They stay in their layers.
                        let new = |old: &vertex_xopp::Element| {
                            let mut olds = selection.elements.iter();
                            let index = olds.position(|other| std::ptr::eq(&**other, old))?;
                            elements.get(index).cloned()
                        };
                        let editor = &mut self.session.editor;
                        let changed = editor.change("Run plugin", &selection, new);
                        self.session.choose(Some(changed));
                    } else if let Some(page) = self.session.editor.index_of(selection.page) {
                        self.session.delete_chosen();
                        self.session.paste(page, None, elements);
                    }
                }
                Action::AddPage(new) => {
                    self.session.editor.insert_pages(page + 1, vec![new]);
                }
                action => later.push(action),
            }
        }
        self.session.editor.end_group();
        for action in later {
            match action {
                Action::Message(text) => {
                    self.notify_user(Notification::info(text), window, cx);
                }
                Action::Run(id) if may_run(&id) => self.run(&id, window, cx),
                Action::Run(id) => {
                    let message = tr_with("Plugins cannot run {}", id);
                    self.show_error(message, window, cx);
                }
                Action::Ask { title, fields } => {
                    self.ask_for_plugin(plugin.to_owned(), title, fields, window, cx);
                }
                _ => {}
            }
        }
    }

    fn ask_for_plugin(
        &mut self,
        plugin: String,
        title: String,
        fields: Vec<Field>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inputs = fields.into_iter().map(|field| {
            let input = Self::input(field.value, window, cx);
            (field.id, SharedString::from(field.label), input)
        });
        let inputs: Vec<_> = inputs.collect();
        let shown = inputs.clone();
        self.ask(
            title.into(),
            move |_| {
                let rows = shown.iter();
                let rows = rows.map(|(_, label, input)| row(label.clone(), Input::new(input)));
                rows.map(IntoElement::into_any_element).collect()
            },
            move |shell, window, cx| {
                let values = inputs.iter();
                let values = values.map(|(id, _, input)| {
                    let value = input.read(cx).value().to_string();
                    (id.clone(), value)
                });
                let values: Vec<_> = values.collect();
                shell.call_plugin(&plugin, window, cx, move |plugin, view| {
                    plugin.answer(&values, view)
                });
                true
            },
            window,
            cx,
        );
    }

    pub fn manage_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (found, broken) = available();
        let choices = found.into_iter().map(|found| {
            let enabled = self.settings.plugins.contains(&found.id);
            (found, cx.new(|_| enabled))
        });
        let choices: Vec<_> = choices.collect();
        let problems = broken
            .into_iter()
            .map(|(folder, error)| SharedString::from(format!("{}: {error}", folder.display())));
        let problems: Vec<_> = problems.collect();
        let folder = settings::plugin_directory().unwrap_or_default();
        let folder = tr_with("Folder for more plugins: {}", folder.display());
        let shown = choices.clone();
        self.ask(
            tr("Plugins"),
            move |cx| {
                let theme = cx.theme();
                let quiet = |text: SharedString| {
                    let color = theme.muted_foreground;
                    div().text_xs().text_color(color).child(text)
                };
                let mut rows = vec![];
                for (index, (found, enabled)) in shown.iter().enumerate() {
                    let (manifest, state) = (&found.manifest, enabled.clone());
                    let mut about = vec![manifest.description.clone()];
                    about.push(format!("{} {}", manifest.author, manifest.version));
                    about.retain(|text| !text.trim().is_empty());
                    let choice = Checkbox::new(("plugin", index))
                        .label(manifest.name.clone())
                        .checked(*enabled.read(cx))
                        .on_click(move |checked, window, cx| {
                            state.update(cx, |state, _| *state = *checked);
                            window.refresh();
                        });
                    let about = quiet(about.join(" - ").into()).pl_6();
                    rows.push(div().child(choice).child(about).into_any_element());
                }
                for problem in &problems {
                    let text = div().text_xs().text_color(theme.danger);
                    rows.push(text.child(problem.clone()).into_any_element());
                }
                rows.push(quiet(folder.clone()).into_any_element());
                rows
            },
            move |shell, window, cx| {
                let enabled = choices.iter().filter(|(_, enabled)| *enabled.read(cx));
                shell.settings.plugins = enabled.map(|(found, _)| found.id.clone()).collect();
                shell.save_settings();
                shell.load_plugins(window, cx);
                true
            },
            window,
            cx,
        );
    }
}

/// The commands of all plugins.
pub fn menu(mut menu: PopupMenu, shell: &Entity<Shell>, cx: &App) -> PopupMenu {
    for loaded in &shell.read(cx).extensions.loaded {
        menu = menu.label(loaded.name.clone());
        for command in &loaded.commands {
            let id = format!("{PREFIX}{}.{}", loaded.id, command.id);
            let shell = shell.clone();
            let item = PopupMenuItem::new(command.label.clone());
            menu = menu.item(item.on_click(move |_, window, cx| {
                shell.update(cx, |shell, cx| shell.run(&id, window, cx));
            }));
        }
        menu = menu.separator();
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::may_run;

    #[test]
    fn plugins_cannot_decide_about_documents() {
        assert!(may_run("view.fit-page") && may_run("edit.undo"));
        assert!(!may_run("file.save") && !may_run("file.quit") && !may_run("unknown"));
        assert!(!may_run("audio.record") && !may_run("plugins.manage"));
        assert!(!may_run("plugin.align.left"));
    }
}
