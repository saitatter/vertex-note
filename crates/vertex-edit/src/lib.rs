// SPDX-License-Identifier: AGPL-3.0-or-later
//! Editing of documents: undo history, tools, and selections. Knows nothing about the UI.

mod editor;
mod erase;
mod recognize;
mod recovery;
mod select;
pub mod shape;
mod stroke;
mod transform;

pub use editor::{Editor, Event, PageId, Position, Saved, Snapshot};
pub use erase::cut;
pub use recognize::recognize;
pub use recovery::{Abandoned, Backup, Recovery};
pub use select::{Arrange, Layers, Selection, copy, frame, parse, union};
pub use stroke::{Draft, touches};
pub use transform::{Freedom, Transform, corners, recolored, transformed, with_width};
