// SPDX-License-Identifier: AGPL-3.0-or-later
//! Translations of the user interface. The English text is the key, so what is missing is shown in English.

use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

use gpui::SharedString;

type Texts = HashMap<String, String>;

/// Codes, names, and contents of the files in `locales`.
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("en", "English", ""),
    ("ro", "Română", include_str!("../locales/ro.toml")),
];

static CURRENT: RwLock<&str> = RwLock::new("en");
static TEXTS: LazyLock<RwLock<Texts>> = LazyLock::new(RwLock::default);

fn parse(contents: &str) -> Texts {
    toml::from_str(contents).unwrap_or_default()
}

/// `None` selects the language of the system.
pub fn select(code: Option<&str>) {
    let system = || sys_locale::get_locale().unwrap_or_default();
    let code = code.map_or_else(system, str::to_owned);
    let language = code.split(['-', '_']).next().unwrap_or_default();
    let found = LANGUAGES.iter().find(|(code, ..)| *code == language);
    let texts = found.map_or_else(Texts::new, |(.., contents)| parse(contents));
    if let Ok(mut current) = CURRENT.write() {
        *current = found.map_or("en", |(code, ..)| code);
    }
    if let Ok(mut current) = TEXTS.write() {
        *current = texts;
    }
}

/// Code of the language that is shown.
pub fn current() -> &'static str {
    CURRENT.read().map_or("en", |code| *code)
}

pub fn tr(text: &str) -> SharedString {
    let texts = TEXTS.read().ok();
    let translated = texts.as_ref().and_then(|texts| texts.get(text));
    SharedString::from(translated.map_or(text, String::as_str).to_owned())
}

/// Like [`tr`], and replaces `{}` by a value.
pub fn tr_with(text: &str, value: impl std::fmt::Display) -> SharedString {
    tr(text).replacen("{}", &value.to_string(), 1).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Everything that is passed to `tr` or is the name of a command or menu.
    fn used() -> BTreeSet<String> {
        let mut texts: BTreeSet<String> = crate::commands::COMMANDS
            .iter()
            .map(|command| command.label.to_owned())
            .chain(
                crate::commands::MENUS
                    .iter()
                    .map(|(name, _)| (*name).to_owned()),
            )
            .collect();
        let sources = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap();
        for source in sources {
            let source = std::fs::read_to_string(source.unwrap().path()).unwrap();
            for call in ["tr(\"", "tr_with(\"", "tr(\n", "tr_with(\n"] {
                for (at, _) in source.match_indices(call) {
                    let rest = source[at + call.len()..].trim_start();
                    let rest = if call.ends_with('"') {
                        rest
                    } else {
                        let Some(rest) = rest.strip_prefix('"') else {
                            continue;
                        };
                        rest
                    };
                    texts.insert(rest.split('"').next().unwrap().to_owned());
                }
            }
        }
        texts.retain(|text| !text.contains('\\') && !text.is_empty());
        texts
    }

    #[test]
    fn translations_are_complete() {
        for (code, _, contents) in LANGUAGES.iter().filter(|(.., c)| !c.is_empty()) {
            let texts: Texts = toml::from_str(contents).unwrap();
            let missing: Vec<_> = used()
                .into_iter()
                .filter(|text| !texts.contains_key(text))
                .collect();
            assert!(missing.is_empty(), "missing in {code}: {missing:#?}");
            for (text, translation) in &texts {
                let count = |text: &str| text.matches("{}").count();
                assert_eq!(count(text), count(translation), "{text}");
            }
        }
    }
}
