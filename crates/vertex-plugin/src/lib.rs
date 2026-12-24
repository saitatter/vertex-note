// SPDX-License-Identifier: AGPL-3.0-or-later
//! Plugins are Luau scripts that cannot reach files, the network, or other programs.
//!
//! They work on a copy of what they need, and return what should happen. The application does it once the script
//! succeeded, so that a plugin with a mistake never leaves something half done.

mod elements;
mod manifest;
mod script;

use std::sync::Arc;

use thiserror::Error;
use vertex_xopp::{Element, Page};

pub use manifest::{Found, Manifest, builtin, search};
pub use script::{Command, Plugin};

/// Version of the interface, which `plugin.toml` refers to.
pub const API: u32 = 1;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("plugin.toml: {0}")]
    Manifest(#[from] toml::de::Error),
    #[error("the plugin needs version {0} of the interface, but this is version {API}")]
    Api(u32),
    #[error("{0} is not a valid name for a file of the plugin")]
    FileName(String),
    #[error("{0}")]
    Script(#[from] mlua::Error),
    #[error("there is no command {0}")]
    MissingCommand(String),
}

/// What a script sees.
#[derive(Clone, Default)]
pub struct Context {
    pub pages: Vec<Page>,
    /// The current one.
    pub page: usize,
    pub selection: Vec<Arc<Element>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub value: String,
}

/// What a script wants.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// On the current page.
    Add(Vec<Element>),
    ReplaceSelection(Vec<Element>),
    DeleteSelection,
    /// After the current page.
    AddPage(Page),
    Message(String),
    /// A command of the application.
    Run(String),
    /// Calls [`Plugin::answer`] with the values.
    Ask {
        title: String,
        fields: Vec<Field>,
    },
}
