// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
mod canvas;
mod commands;
mod customize;
mod dialogs;
mod export;
mod extensions;
mod files;
mod language;
mod latex;
mod panels;
mod pen;
mod reading;
mod settings;
mod shell;
mod sound;
mod tiles;
mod touch;
mod typing;

use std::path::PathBuf;

use gpui::*;
use gpui_component::Root;

use settings::Settings;
use shell::Shell;

fn main() {
    let file = std::env::args_os().nth(1).map(PathBuf::from);
    let app = gpui_platform::application().with_assets(assets::Assets);
    app.run(move |cx| {
        gpui_component::init(cx);
        let (settings, problem) = Settings::load();
        language::select(settings.language.as_deref());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let titlebar = TitlebarOptions {
            title: Some("VertexNote".into()),
            ..Default::default()
        };
        let options = WindowOptions {
            titlebar: Some(titlebar),
            window_min_size: Some(size(px(480.0), px(320.0))),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            Shell::apply_theme(settings.theme, window, cx);
            let shell = cx.new(|cx| Shell::new(file, settings, problem, window, cx));
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
