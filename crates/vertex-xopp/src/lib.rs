// SPDX-License-Identifier: GPL-3.0-or-later
//! Document model plus loading and saving of `.xopp`/`.xoj` files.
//!
//! The format handling follows the Xournal++ `LoadHandler`, `XmlParser` and `SaveHandler`.

mod geometry;
mod load;
mod model;
mod save;

pub use load::{LoadError, Loaded, load, load_bytes};
pub use model::*;
pub use save::{SaveError, replace_file, save, to_xml};
