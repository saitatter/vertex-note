// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is remembered between sessions.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vertex_edit::{Options, Tool};

use crate::toolbar::Workspace;

/// Overrides where settings and backups are, for tests and portable installations.
const HOME: &str = "VERTEXNOTE_HOME";
const RECENT: usize = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Touch {
    /// One finger moves the page, two zoom.
    #[default]
    Move,
    /// One finger writes, two move and zoom.
    Write,
    /// Only pens and mice do something.
    Ignore,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `None` is the language of the system.
    pub language: Option<String>,
    pub theme: Theme,
    pub touch: Touch,
    pub tool: Tool,
    /// Seconds between backups.
    pub backup_interval: u64,
    pub columns: usize,
    pub sidebar: bool,
    /// Colors of the toolbar.
    pub palette: Vec<String>,
    pub workspace: Workspace,
    /// Toolbars that the user changed: ids of commands and parts, `|` between groups, `/` between rows.
    pub toolbars: BTreeMap<Workspace, Vec<String>>,
    /// Shortcuts that replace the ones of the commands.
    pub keys: BTreeMap<String, String>,
    /// Where recordings are written to, unless the standard folder is used.
    pub recordings: Option<PathBuf>,
    /// Command that translates LaTeX. `{}` is the name of the file.
    pub latex: String,
    /// Replaces the standard template, which defines what formulas can use.
    pub latex_template: Option<PathBuf>,
    pub check_updates: bool,
    /// Plugins that are switched on.
    pub plugins: Vec<String>,
    pub recent: Vec<PathBuf>,
    pub options: Options,
}

impl Default for Settings {
    fn default() -> Self {
        let palette = [
            "#000000", "#007a2f", "#00a0a0", "#2940d0", "#5d5d5d", "#c30010", "#c80096", "#ff8c00",
            "#ffcc00", "#6339c8", "#ffffff",
        ];
        Self {
            language: None,
            theme: Theme::System,
            touch: Touch::Move,
            tool: Tool::Pen,
            backup_interval: 30,
            columns: 1,
            sidebar: true,
            palette: palette.map(str::to_owned).to_vec(),
            workspace: Workspace::Write,
            toolbars: BTreeMap::new(),
            keys: BTreeMap::new(),
            recordings: None,
            latex: "pdflatex -halt-on-error -interaction=nonstopmode -no-shell-escape {}".into(),
            latex_template: None,
            check_updates: false,
            plugins: vec![],
            recent: vec![],
            options: Options::default(),
        }
    }
}

fn directory(standard: fn() -> Option<PathBuf>) -> Option<PathBuf> {
    match std::env::var_os(HOME) {
        Some(home) => Some(PathBuf::from(home)),
        None => Some(standard()?.join("VertexNote")),
    }
}

pub fn config_directory() -> Option<PathBuf> {
    directory(dirs::config_dir)
}

pub fn recovery_directory() -> Option<PathBuf> {
    Some(directory(dirs::data_local_dir)?.join("recovery"))
}

pub fn plugin_directory() -> Option<PathBuf> {
    Some(config_directory()?.join("plugins"))
}

pub fn recordings_directory() -> Option<PathBuf> {
    Some(directory(dirs::data_local_dir)?.join("audio"))
}

/// The settings of the Qt application are in another file, so that both can be used side by side.
fn file() -> Option<PathBuf> {
    Some(config_directory()?.join("vertexnote.toml"))
}

impl Settings {
    /// Falls back to the defaults. Also returns why the file could not be used, in which case it must be kept.
    pub fn load() -> (Self, Option<String>) {
        file().map_or_else(Default::default, |file| Self::read(&file))
    }

    fn read(file: &Path) -> (Self, Option<String>) {
        let contents = match fs::read_to_string(file) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default().into(),
            Err(error) => return (Self::default(), Some(error.to_string())),
        };
        match toml::from_str(&contents) {
            Ok(settings) => (settings, None),
            Err(error) => {
                let kept = file.with_extension("toml.invalid");
                let _ = fs::rename(file, &kept);
                let reason = format!("{error}\n{}", kept.display());
                (Self::default(), Some(reason))
            }
        }
    }

    pub fn toolbar(&self) -> Vec<String> {
        let standard = || self.workspace.standard().iter().map(|id| (*id).to_owned());
        let changed = self.toolbars.get(&self.workspace).cloned();
        changed.unwrap_or_else(|| standard().collect())
    }

    pub fn set_toolbar(&mut self, toolbar: Vec<String>) {
        // A standard that changes later has to be seen.
        if toolbar == self.workspace.standard() {
            self.toolbars.remove(&self.workspace);
        } else {
            self.toolbars.insert(self.workspace, toolbar);
        }
    }

    pub fn save(&self) -> io::Result<()> {
        file().map_or(Ok(()), |file| self.write(&file))
    }

    fn write(&self, file: &Path) -> io::Result<()> {
        let contents = toml::to_string_pretty(self).map_err(io::Error::other)?;
        if let Some(directory) = file.parent() {
            fs::create_dir_all(directory)?;
        }
        // Another instance may read it at the same time.
        let new = file.with_extension(format!("{}.new", std::process::id()));
        fs::write(&new, contents)?;
        fs::rename(new, file)
    }

    pub fn remember(&mut self, document: &Path) {
        let path = std::path::absolute(document).unwrap_or_else(|_| document.to_owned());
        self.recent.retain(|recent| *recent != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT);
    }
}

impl From<Settings> for (Settings, Option<String>) {
    fn from(settings: Settings) -> Self {
        (settings, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart() {
        let name = format!("vertex-settings-{}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        let file = directory.join("vertexnote.toml");
        assert_eq!(Settings::read(&file), (Settings::default(), None));

        let mut settings = Settings::default();
        settings.options.pen.width = 2.5;
        settings.keys.insert("file.save".into(), "f2".into());
        for index in 0..20 {
            settings.remember(Path::new(&format!("{index}.xopp")));
        }
        assert_eq!(settings.recent.len(), RECENT);
        settings.write(&file).unwrap();
        assert_eq!(Settings::read(&file), (settings, None));

        // Files of other versions may lack something.
        fs::write(&file, "columns = 2\n[options]\npressure = false").unwrap();
        let (partial, error) = Settings::read(&file);
        assert!(partial.columns == 2 && !partial.options.pressure && error.is_none());

        fs::write(&file, "columns = [").unwrap();
        let (_, error) = Settings::read(&file);
        assert!(error.is_some() && file.with_extension("toml.invalid").exists());
        fs::remove_dir_all(directory).unwrap();
    }
}
