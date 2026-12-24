// SPDX-License-Identifier: AGPL-3.0-or-later
//! Backups of unsaved documents, which are offered to the user after a crash.
//!
//! Every open document has a locked file. The system releases the lock whenever the application ends, for whatever
//! reason. A backup next to a file that is not locked therefore belongs to a document that was not closed properly.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use vertex_xopp::SaveError;

use crate::{Editor, Snapshot};

const LOCK: &str = "lock";
const DOCUMENT: &str = "xopp";
const ORIGIN: &str = "origin";

/// The place for the backups of one open document.
#[derive(Debug)]
pub struct Recovery {
    lock: PathBuf,
    /// Keeps the lock.
    _file: File,
}

/// What was left behind by a document that was not closed properly.
#[derive(Debug)]
pub struct Abandoned {
    place: Recovery,
    /// Where the document was saved last.
    pub origin: Option<PathBuf>,
    pub time: SystemTime,
}

impl Recovery {
    pub fn start(directory: &Path) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        let time = time.unwrap_or_default().as_millis();
        for attempt in 0.. {
            let name = format!("{time}-{}-{attempt}.{LOCK}", std::process::id());
            let lock = directory.join(name);
            match File::create_new(&lock) {
                Ok(file) => {
                    file.lock()?;
                    return Ok(Self { lock, _file: file });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        unreachable!()
    }

    /// The backup of the current state, to be written by any thread.
    pub fn backup(&self, editor: &Editor) -> Backup {
        Backup {
            snapshot: editor.snapshot(&self.lock.with_extension(DOCUMENT)),
            origin: self.lock.with_extension(ORIGIN),
            path: editor.path().map(Path::to_owned),
        }
    }

    /// Has to be called once the document is saved, or its changes are discarded by the user.
    pub fn clear(&self) {
        let document = self.lock.with_extension(DOCUMENT);
        // Attachments are named after the document.
        let name = document.file_name().unwrap_or_default().to_string_lossy();
        let directory = self.lock.parent().unwrap_or(Path::new(""));
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(&*name) {
                let _ = fs::remove_file(entry.path());
            }
        }
        let _ = fs::remove_file(self.lock.with_extension(ORIGIN));
    }

    /// Has to be called when the document is closed. Otherwise it counts as abandoned.
    pub fn finish(self) {
        self.clear();
        let Self { lock, _file } = self;
        drop(_file);
        let _ = fs::remove_file(lock);
    }

    /// Finds the backups of documents that were not closed properly, the latest first.
    pub fn abandoned(directory: &Path) -> Vec<Abandoned> {
        let entries = fs::read_dir(directory).into_iter().flatten().flatten();
        let locks = entries.map(|entry| entry.path());
        let locks = locks.filter(|path| path.extension().is_some_and(|e| e == LOCK));
        let mut found: Vec<_> = locks.filter_map(|lock| Abandoned::take(&lock)).collect();
        found.sort_by_key(|abandoned| std::cmp::Reverse(abandoned.time));
        found
    }
}

/// A document that is about to be written as a backup.
pub struct Backup {
    snapshot: Snapshot,
    origin: PathBuf,
    path: Option<PathBuf>,
}

impl Backup {
    pub fn write(self) -> Result<(), SaveError> {
        let failed = |error| SaveError::Io(self.origin.clone(), error);
        match &self.path {
            Some(path) => {
                let mut file = File::create(&self.origin).map_err(failed)?;
                file.write_all(path.as_os_str().as_encoded_bytes())
                    .map_err(failed)?;
            }
            None => drop(fs::remove_file(&self.origin)),
        }
        self.snapshot.write().map(drop)
    }
}

impl Abandoned {
    fn take(lock: &Path) -> Option<Self> {
        let file = File::options().read(true).write(true).open(lock).ok()?;
        if let Err(TryLockError::WouldBlock) = file.try_lock() {
            return None;
        }
        let place = Recovery {
            lock: lock.to_owned(),
            _file: file,
        };
        let backup = fs::metadata(lock.with_extension(DOCUMENT));
        let Some(time) = backup.ok().and_then(|backup| backup.modified().ok()) else {
            // Nothing was changed.
            place.finish();
            return None;
        };
        let origin = fs::read(lock.with_extension(ORIGIN)).ok();
        let origin = origin.and_then(|path| String::from_utf8(path).ok());
        Some(Self {
            place,
            origin: origin.map(PathBuf::from),
            time,
        })
    }

    /// Opens the backup as an unsaved document. The backup stays in its place until that is closed or saved.
    /// The document cannot be saved over the original without asking, as that may have changed since.
    pub fn open(self) -> Result<(Editor, Recovery), (vertex_xopp::LoadError, Self)> {
        let path = self.place.lock.with_extension(DOCUMENT);
        match Editor::recover(&path) {
            Ok(editor) => Ok((editor, self.place)),
            Err(error) => Err((error, self)),
        }
    }

    pub fn discard(self) {
        self.place.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vertex_xopp::{Element, PdfSource, Stroke};

    fn directory(name: &str) -> PathBuf {
        let name = format!("vertex-recovery-{name}-{}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&directory);
        directory
    }

    fn files(directory: &Path) -> usize {
        fs::read_dir(directory).unwrap().count()
    }

    fn changed() -> Editor {
        let mut editor = Editor::new();
        let stroke = Stroke {
            points: vec![[1.0, 2.0], [3.0, 4.0]],
            ..Stroke::default()
        };
        editor.add(0, "Write", vec![Arc::new(Element::Stroke(stroke))]);
        editor
    }

    #[test]
    fn unsaved_documents_can_be_recovered() {
        let directory = directory("crash");
        let editor = changed();
        let recovery = Recovery::start(&directory).unwrap();
        recovery.backup(&editor).write().unwrap();
        // Still open.
        assert!(Recovery::abandoned(&directory).is_empty());
        drop(recovery);

        let mut found = Recovery::abandoned(&directory);
        assert_eq!((found.len(), &found[0].origin), (1, &None));
        // Another window does not offer it again.
        assert!(Recovery::abandoned(&directory).is_empty());
        let (recovered, place) = found.remove(0).open().unwrap();
        assert!(recovered.is_modified() && recovered.path().is_none());
        assert_eq!(recovered.pages()[0].layers, editor.pages()[0].layers);

        // Lost again before it was changed or saved.
        drop(place);
        let mut found = Recovery::abandoned(&directory);
        assert_eq!(found.len(), 1);
        found.remove(0).discard();
        assert_eq!(files(&directory), 0);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn nothing_is_left_of_closed_documents() {
        let directory = directory("closed");
        let recovery = Recovery::start(&directory).unwrap();
        let other = Recovery::start(&directory).unwrap();
        let mut document = changed().document().clone();
        document.pdf = Some(PdfSource {
            path: "bg.pdf".into(),
            attached: true,
            data: Some(Arc::new(b"not a PDF".to_vec())),
        });
        document.pages[0].background = vertex_xopp::Background::Pdf { page: 0 };
        let editor = Editor::with(document, Some("some/where.xopp".into()));
        recovery.backup(&editor).write().unwrap();
        assert_eq!(files(&directory), 5);
        recovery.finish();
        assert_eq!(files(&directory), 1);
        drop(other);
        assert!(Recovery::abandoned(&directory).is_empty());
        assert_eq!(files(&directory), 0);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn damaged_backups_are_not_deleted() {
        let directory = directory("damaged");
        let recovery = Recovery::start(&directory).unwrap();
        fs::write(recovery.lock.with_extension(DOCUMENT), "nonsense").unwrap();
        drop(recovery);
        let found = Recovery::abandoned(&directory).remove(0);
        let (_, abandoned) = found.open().err().unwrap();
        drop(abandoned);
        assert_eq!(Recovery::abandoned(&directory).len(), 1);
        fs::remove_dir_all(directory).unwrap();
    }
}
