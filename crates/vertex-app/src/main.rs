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
mod fonts;
mod handwriting;
mod language;
mod latex;
mod look;
mod panels;
#[cfg(windows)]
mod pen;
mod pictures;
mod reading;
mod settings;
mod shell;
mod sound;
#[cfg(any(test, not(windows)))]
mod stylus;
mod tiles;
mod toolbar;
#[cfg(windows)]
mod touch;
mod typing;
mod updates;

use std::path::PathBuf;

use gpui::*;
use gpui_component::Root;

use settings::Settings;
use shell::Shell;

fn main() {
    let file = std::env::args_os().nth(1).map(PathBuf::from);
    let app = gpui_platform::application().with_assets(assets::Assets);
    // macOS sends documents to the running application instead of passing arguments.
    let (sender, opened) = async_channel::unbounded();
    app.on_open_urls(move |urls| {
        for url in urls {
            let url = url::Url::parse(&url).ok();
            if let Some(path) = url.and_then(|url| url.to_file_path().ok()) {
                let _ = sender.try_send(path);
            }
        }
    });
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
            // Finds the icon in the desktop file on Linux.
            app_id: Some("app.vertexnote.VertexNotePreview".into()),
            window_min_size: Some(size(px(480.0), px(320.0))),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            look::apply_theme(settings.theme, window, cx);
            let shell = cx.new(|cx| Shell::new(file, opened, settings, problem, window, cx));
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
