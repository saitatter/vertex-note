// SPDX-License-Identifier: AGPL-3.0-or-later
//! Asks GitHub for the latest release. Only when the user wants it, and nothing is downloaded or installed.

use std::time::Duration;

use anyhow::{Context as _, Result};
use gpui::{Context, Window};
use gpui_component::button::Button;
use gpui_component::notification::Notification;
use semver::Version;
use serde::Deserialize;

use crate::language::{tr, tr_with};
use crate::shell::Shell;

const LATEST: &str = "https://api.github.com/repos/saitatter/vertex-note/releases/latest";
const PAGES: &str = "https://github.com/saitatter/vertex-note/releases";
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
}

/// Tags are versions with something before them, like `vertex-note-v1.2.3`.
fn version_of(tag: &str) -> Option<Version> {
    let start = tag.find(|letter: char| letter.is_ascii_digit())?;
    Version::parse(&tag[start..]).ok()
}

/// The latest version if it is newer than this one.
fn newer(answer: &str, current: &str) -> Result<Option<Version>> {
    let answer: Answer = serde_json::from_str(answer)?;
    let latest = version_of(&answer.tag_name).context("the release has no version")?;
    Ok((latest > Version::parse(current)?).then_some(latest))
}

fn check() -> Result<Option<Version>> {
    let config = ureq::Agent::config_builder().timeout_global(Some(PATIENCE));
    let agent: ureq::Agent = config
        .https_only(true)
        .user_agent("VertexNote")
        .build()
        .into();
    let request = agent
        .get(LATEST)
        .header("Accept", "application/vnd.github+json");
    let mut answer = request.call()?;
    let text = answer
        .body_mut()
        .with_config()
        .limit(1 << 20)
        .read_to_string()?;
    newer(&text, env!("CARGO_PKG_VERSION"))
}

impl Shell {
    /// With `quiet`, only news are shown.
    pub fn check_for_updates(&mut self, quiet: bool, window: &mut Window, cx: &mut Context<Self>) {
        let result = cx.background_executor().spawn(async { check() });
        let show = async move |this: gpui::WeakEntity<Self>, cx: &mut gpui::AsyncWindowContext| {
            let result = result.await;
            let _ = this.update_in(cx, |shell, window, cx| match result {
                Ok(Some(version)) => {
                    let message = tr_with("Version {} is available", version);
                    let news = Notification::info(message).autohide(false);
                    let news = news.action(|_, _, _| {
                        let open = Button::new("release").label(tr("Show"));
                        open.on_click(|_, _, cx| cx.open_url(PAGES))
                    });
                    shell.notify_user(news, window, cx);
                }
                _ if quiet => {}
                Ok(None) => {
                    let message = tr("This is the latest version");
                    shell.notify_user(Notification::info(message), window, cx);
                }
                Err(error) => {
                    let message = tr("Could not check for updates");
                    shell.show_error(format!("{message}\n{error}"), window, cx);
                }
            });
        };
        cx.spawn_in(window, show).detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{newer, version_of};

    #[test]
    fn versions_are_compared() {
        let answer = |tag: &str| format!("{{\"tag_name\": \"{tag}\", \"other\": 1}}");
        let check = |tag: &str, current| newer(&answer(tag), current).unwrap();
        let version = |text| version_of(text).unwrap();
        assert_eq!(
            check("vertex-note-v0.10.0", "0.9.1"),
            Some(version("0.10.0"))
        );
        assert_eq!(check("v1.0.0", "1.0.0-alpha.2"), Some(version("1.0.0")));
        assert_eq!(check("vertex-note-v0.3.1", "0.4.0-alpha.0"), None);
        assert_eq!(check("0.4.0", "0.4.0"), None);
        assert!(newer(&answer("nightly"), "0.4.0").is_err());
        assert!(newer("{\"message\": \"rate limit\"}", "0.4.0").is_err());
    }
}
