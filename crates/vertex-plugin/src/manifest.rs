// SPDX-License-Identifier: AGPL-3.0-or-later

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

use crate::{API, PluginError};

/// Contents of `plugin.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub api: u32,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    /// The script, next to `plugin.toml`.
    #[serde(default = "main")]
    pub main: String,
}

fn main() -> String {
    "main.luau".to_owned()
}

#[derive(Clone, Debug)]
enum Place {
    Folder(PathBuf),
    Builtin(&'static str),
}

/// A plugin that can be switched on.
#[derive(Clone, Debug)]
pub struct Found {
    /// Name of its folder.
    pub id: String,
    pub manifest: Manifest,
    place: Place,
}

fn parse(text: &str) -> Result<Manifest, PluginError> {
    let manifest: Manifest = toml::from_str(text)?;
    if manifest.api != API {
        return Err(PluginError::Api(manifest.api));
    }
    let mut parts = Path::new(&manifest.main).components();
    if !matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    ) {
        return Err(PluginError::FileName(manifest.main));
    }
    Ok(manifest)
}

impl Found {
    pub fn is_builtin(&self) -> bool {
        matches!(self.place, Place::Builtin(_))
    }

    pub fn script(&self) -> Result<String, PluginError> {
        match &self.place {
            Place::Folder(folder) => Ok(fs::read_to_string(folder.join(&self.manifest.main))?),
            Place::Builtin(script) => Ok((*script).to_owned()),
        }
    }
}

/// Plugins that are part of the application, which also serve as examples.
pub fn builtin() -> Vec<Found> {
    let plugins = [
        (
            "align",
            include_str!("../plugins/align/plugin.toml"),
            include_str!("../plugins/align/main.luau"),
        ),
        (
            "polygon",
            include_str!("../plugins/polygon/plugin.toml"),
            include_str!("../plugins/polygon/main.luau"),
        ),
    ];
    let found = plugins.into_iter().filter_map(|(id, manifest, script)| {
        Some(Found {
            id: id.to_owned(),
            manifest: parse(manifest).ok()?,
            place: Place::Builtin(script),
        })
    });
    found.collect()
}

/// Everything in a folder of plugins, and what is wrong with the others.
pub fn search(folder: &Path) -> (Vec<Found>, Vec<(PathBuf, PluginError)>) {
    let (mut found, mut broken) = (vec![], vec![]);
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut folders: Vec<_> = entries.map(|entry| entry.path()).collect();
    folders.sort();
    for folder in folders {
        let file = folder.join("plugin.toml");
        if !file.is_file() {
            continue;
        }
        let manifest = fs::read_to_string(&file).map_err(PluginError::from);
        match manifest.and_then(|text| parse(&text)) {
            Ok(manifest) => found.push(Found {
                id: folder
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                manifest,
                place: Place::Folder(folder),
            }),
            Err(error) => broken.push((folder, error)),
        }
    }
    (found, broken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifests_are_checked() {
        let good = parse("name = \"Test\"\napi = 1").unwrap();
        assert_eq!(good.main, "main.luau");
        assert!(matches!(
            parse("name = \"Test\"\napi = 2"),
            Err(PluginError::Api(2))
        ));
        assert!(parse("api = 1").is_err());
        for main in ["../other.luau", "/etc/passwd", "a/b.luau", ".."] {
            let text = format!("name = \"Test\"\napi = 1\nmain = \"{main}\"");
            assert!(
                matches!(parse(&text), Err(PluginError::FileName(_))),
                "{main}"
            );
        }
    }

    #[test]
    fn folders_are_searched() {
        let folder = std::env::temp_dir().join(format!("vertex-plugins-{}", std::process::id()));
        for (id, manifest) in [("good", "name = \"Good\"\napi = 1"), ("bad", "nonsense")] {
            fs::create_dir_all(folder.join(id)).unwrap();
            fs::write(folder.join(id).join("plugin.toml"), manifest).unwrap();
        }
        fs::create_dir_all(folder.join("unrelated")).unwrap();
        fs::write(folder.join("good/main.luau"), "return 1").unwrap();
        let (found, broken) = search(&folder);
        assert_eq!((found.len(), broken.len()), (1, 1));
        assert_eq!(
            (found[0].id.as_str(), found[0].manifest.name.as_str()),
            ("good", "Good")
        );
        assert_eq!(found[0].script().unwrap(), "return 1");
        assert!(search(&folder.join("missing")).0.is_empty());
        fs::remove_dir_all(&folder).unwrap();
    }
}
