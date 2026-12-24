// SPDX-License-Identifier: AGPL-3.0-or-later
//! Editing of documents: undo history, tools, and selections. Knows nothing about the UI.

mod editor;
mod erase;
mod handwriting;
mod parts;
mod recognize;
mod recovery;
mod select;
mod session;
pub mod shape;
mod smooth;
mod stroke;
mod tools;
mod transform;

pub use editor::{Editor, Event, PageId, Position, Saved, Snapshot};
pub use erase::cut;
pub use handwriting::Word;
pub use parts::{CONSTRAINTS, Side};
pub use recognize::recognize;
pub use recovery::{Abandoned, Backup, Recovery};
pub use select::{Arrange, Layers, Selection, copy, frame, parse, union};
pub use session::{Chosen, GRAB, Handle, Overlay, Parts, Pointer, Session, Typing};
pub use stroke::{Draft, touches};
pub use tools::{EraserMode, Options, Recognize, Style, Tool};
pub use transform::{Freedom, Transform, corners, recolored, transformed, with_width};
