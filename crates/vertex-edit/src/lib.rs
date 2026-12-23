// SPDX-License-Identifier: AGPL-3.0-or-later
//! Editing of documents: undo history, tools, and selections. Knows nothing about the UI.

mod editor;
mod recovery;
mod stroke;

pub use editor::{Editor, Event, PageId, Position, Saved, Snapshot};
pub use recovery::{Abandoned, Backup, Recovery};
pub use stroke::{Draft, touches};
