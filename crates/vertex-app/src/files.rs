// SPDX-License-Identifier: AGPL-3.0-or-later
//! Documents, backups, images, and the clipboard.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui::*;
use gpui_component::notification::Notification;
use vertex_edit::{Abandoned, Editor, copy, parse};
use vertex_xopp::{Element, Image as Picture, Rect, Text};

use crate::language::{tr, tr_with};
use crate::shell::Shell;

/// Extensions of files that become part of a page.
const IMAGES: [&str; 8] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff"];
/// Page units per pixel.
const PIXEL: f64 = 0.75;

type Then = Box<dyn FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)>;

/// Files that are written in the background.
#[derive(Default)]
pub struct Writing {
    pub saving: bool,
    /// Continues once the document was saved.
    then: Option<Then>,
    /// Counts up whenever the backup becomes obsolete, so that one that is about to be written is not.
    backups: Arc<Mutex<u64>>,
    /// The revision that the last backup contains.
    backed_up: u64,
}

pub fn has_extension(path: &Path, wanted: &str) -> bool {
    extension(path) == wanted
}

fn extension(path: &Path) -> String {
    let extension = path.extension().unwrap_or_default();
    extension.to_string_lossy().to_lowercase()
}

fn image_of(data: Vec<u8>) -> Option<Element> {
    let (data, [width, height]) = vertex_render::importable(data)?;
    let rect = Rect {
        left: 0.0,
        top: 0.0,
        right: f64::from(width) * PIXEL,
        bottom: f64::from(height) * PIXEL,
    };
    Some(Element::Image(Picture { rect, data }))
}

impl Shell {
    /// The name of the document without its directory.
    pub fn name(&self) -> String {
        let name = self.session.editor.path().and_then(Path::file_name);
        name.map_or_else(
            || tr("Unnamed").to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    // Opening

    pub fn new_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_then(window, cx, |shell, window, cx| {
            shell.replace_document(Editor::new(), window, cx);
        });
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_file(window, cx, |shell, path, window, cx| {
            shell.open_path(path, window, cx);
        });
    }

    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_then(window, cx, move |shell, window, cx| {
            shell.load(&path, window, cx);
        });
    }

    fn choose_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        };
        let choice = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = choice.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |shell, window, cx| then(shell, path, window, cx));
            }
        })
        .detach();
    }

    pub fn load(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let opened = if extension(path) == "pdf" {
            Self::annotate(path).map(|editor| (editor, vec![]))
        } else {
            Editor::open(path).map_err(|error| error.to_string())
        };
        match opened {
            Ok((editor, warnings)) => {
                self.replace_document(editor, window, cx);
                self.settings.remember(path);
                self.save_settings();
                if !warnings.is_empty() {
                    let message = tr("Some of this document could not be read");
                    let warnings = warnings.join("\n");
                    let answers = [tr("OK")].map(PromptButton::new);
                    let level = PromptLevel::Warning;
                    drop(window.prompt(level, &message, Some(&warnings), &answers, cx));
                }
            }
            Err(error) => {
                let message = tr_with("Cannot open {}", path.display());
                self.show_error(format!("{message}\n{error}"), window, cx);
            }
        }
    }

    /// A new document with the pages of a PDF as background.
    fn annotate(path: &Path) -> Result<Editor, String> {
        let data = std::fs::read(path).map_err(|error| error.to_string())?;
        let data = Arc::new(data);
        let sizes = vertex_render::pdf_pages(&data).filter(|sizes| !sizes.is_empty());
        let sizes = sizes.ok_or_else(|| tr("This is not a usable PDF").to_string())?;
        Ok(Editor::annotate(path, data, &sizes))
    }

    pub fn drop_files(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let (images, others): (Vec<_>, Vec<_>) = paths
            .into_iter()
            .partition(|path| IMAGES.contains(&extension(path).as_str()));
        if let Some(path) = others.into_iter().next() {
            self.open_path(path, window, cx);
        } else {
            self.insert_images(images, window, cx);
        }
    }

    // Saving

    /// Asks what to do with changes before the document is closed.
    fn leave_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.finish_typing(cx);
        if self.writing.saving {
            self.writing.then = Some(Box::new(|shell, window, cx| {
                shell.leave_then(window, cx, then);
            }));
            return;
        }
        if !self.session.editor.is_modified() {
            return then(self, window, cx);
        }
        let message = tr("This document has unsaved changes");
        let answers = [tr("Save"), tr("Discard changes"), tr("Cancel")].map(PromptButton::new);
        let answer = window.prompt(PromptLevel::Warning, &message, None, &answers, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |shell, window, cx| match answer {
                Ok(0) => {
                    shell.writing.then = Some(Box::new(then));
                    shell.save(window, cx);
                }
                Ok(1) => then(shell, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_typing(cx);
        match self.session.editor.path().map(Path::to_owned) {
            Some(path) => self.write(path, window, cx),
            None => self.save_as(window, cx),
        }
    }

    /// Asks for a file next to the document.
    pub fn prompt_for_file(
        &self,
        extension: &str,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Option<PathBuf>> + use<> {
        let editor = &self.session.editor;
        let source = editor.document().pdf.as_ref().map(|pdf| pdf.path.clone());
        let source = editor.path().map(Path::to_owned).or(source);
        let directory = source.as_deref().and_then(Path::parent);
        let directory = directory.filter(|directory| directory.is_dir());
        let directory = directory.map(Path::to_owned).or_else(std::env::home_dir);
        let stem = source.as_deref().and_then(Path::file_stem);
        let stem = stem.map_or("note".into(), |stem| stem.to_string_lossy());
        let name = format!("{stem}.{extension}");
        let choice = cx.prompt_for_new_path(&directory.unwrap_or_default(), Some(&name));
        async move { choice.await.ok()?.ok()? }
    }

    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_typing(cx);
        let choice = self.prompt_for_file("xopp", cx);
        cx.spawn_in(window, async move |this, cx| {
            let choice = choice.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if let Some(mut path) = choice {
                    if extension(&path) != "xopp" {
                        path.as_mut_os_string().push(".xopp");
                    }
                    shell.write(path, window, cx);
                } else {
                    // Closing the document was only wanted after saving it.
                    shell.writing.then = None;
                }
            });
        })
        .detach();
    }

    fn write(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.writing.saving {
            return;
        }
        self.writing.saving = true;
        self.status = tr("Saving");
        let snapshot = self.session.editor.snapshot(&path);
        let result = cx.background_executor().spawn(async { snapshot.write() });
        cx.spawn_in(window, async move |this, cx| {
            let result = result.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.writing.saving = false;
                match result {
                    Ok(saved) => {
                        shell.session.editor.finish_save(&saved);
                        shell.status = tr_with("Saved {}", saved.path.display());
                        if !shell.session.editor.is_modified() {
                            shell.clear_backup();
                        }
                        shell.settings.remember(&saved.path);
                        shell.save_settings();
                        shell.update_title(window);
                        if let Some(then) = shell.writing.then.take() {
                            then(shell, window, cx);
                        }
                    }
                    Err(error) => {
                        shell.writing.then = None;
                        shell.status = "".into();
                        let message = tr_with("Cannot save {}", path.display());
                        shell.show_error(format!("{message}\n{error}"), window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // Closing

    /// Whether the window may be closed right now. Otherwise, it closes itself later if the user agrees.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.finish_typing(cx);
        if self.writing.saving || self.session.editor.is_modified() {
            self.leave_then(window, cx, |shell, window, _| {
                shell.close();
                window.remove_window();
            });
            return false;
        }
        self.close();
        true
    }

    pub fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(window, cx) {
            window.remove_window();
        }
    }

    fn close(&mut self) {
        self.silence();
        self.save_settings();
        self.clear_backup();
        if let Some(recovery) = self.recovery.take() {
            recovery.finish();
        }
    }

    // Backups

    pub fn clear_backup(&mut self) {
        let mut current = self
            .writing
            .backups
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *current += 1;
        if let Some(recovery) = &self.recovery {
            recovery.clear();
        }
        self.writing.backed_up = self.session.editor.revision();
    }

    pub fn start_backups(interval: u64, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let interval = Duration::from_secs(interval.max(1));
                cx.background_executor().timer(interval).await;
                let Ok(task) = this.update(cx, |shell, cx| shell.back_up(cx)) else {
                    break;
                };
                if let Some(Err(error)) = match task {
                    Some(task) => Some(task.await),
                    None => None,
                } {
                    let _ = this.update(cx, |shell, cx| {
                        shell.status = tr_with("Cannot back up this document: {}", error);
                        cx.notify();
                    });
                }
            }
        })
    }

    fn back_up(&mut self, cx: &mut Context<Self>) -> Option<Task<Result<(), String>>> {
        let editor = &self.session.editor;
        let revision = editor.revision();
        if !editor.is_modified() || revision == self.writing.backed_up {
            return None;
        }
        let backup = self.recovery.as_ref()?.backup(editor);
        self.writing.backed_up = revision;
        let generation = self.writing.backups.clone();
        let wanted = *generation.lock().unwrap_or_else(PoisonError::into_inner);
        Some(cx.background_executor().spawn(async move {
            let current = generation.lock().unwrap_or_else(PoisonError::into_inner);
            if *current == wanted {
                backup.write().map_err(|error| error.to_string())?;
            }
            Ok(())
        }))
    }

    pub fn offer_recovery(
        &mut self,
        mut abandoned: Vec<Abandoned>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if abandoned.is_empty() {
            return;
        }
        let next = abandoned.remove(0);
        let message = tr("VertexNote was not closed properly");
        let origin = next.origin.as_ref();
        let name = origin.map_or_else(
            || tr("Unnamed").to_string(),
            |origin| origin.display().to_string(),
        );
        let detail = tr_with("There is a backup of unsaved changes: {}", name);
        let answers = [
            tr("Open backup"),
            tr("Ask again later"),
            tr("Discard backup"),
        ]
        .map(PromptButton::new);
        let answer = window.prompt(PromptLevel::Warning, &message, Some(&detail), &answers, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |shell, window, cx| match answer {
                Ok(0) => {
                    // The others are offered again at the next start.
                    shell.leave_then(window, cx, move |shell, window, cx| {
                        shell.open_backup(next, window, cx);
                    });
                }
                Ok(2) => {
                    next.discard();
                    shell.offer_recovery(abandoned, window, cx);
                }
                _ => {}
            });
        })
        .detach();
    }

    fn open_backup(&mut self, backup: Abandoned, window: &mut Window, cx: &mut Context<Self>) {
        match backup.open() {
            Ok((editor, recovery)) => {
                self.replace_document(editor, window, cx);
                if let Some(unused) = self.recovery.replace(recovery) {
                    unused.finish();
                }
            }
            Err((error, _)) => {
                let message = tr("The backup cannot be read");
                self.show_error(format!("{message}\n{error}"), window, cx);
            }
        }
    }

    // Clipboard

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.read_text() {
            return cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        let Some(chosen) = self.session.chosen() else {
            return;
        };
        let elements = &chosen.selection.elements;
        let texts = elements.iter().filter_map(|element| match &**element {
            Element::Text(text) => Some(text.text.as_str()),
            Element::Tex(tex) => Some(tex.source.as_str()),
            _ => None,
        });
        let text = texts.collect::<Vec<_>>().join("\n");
        let item = ClipboardItem::new_string_with_metadata(text, copy(elements));
        cx.write_to_clipboard(item);
    }

    pub fn cut(&mut self, cx: &mut Context<Self>) {
        self.copy(cx);
        self.session.delete_chosen();
        cx.notify();
    }

    pub fn duplicate(&mut self, cx: &mut Context<Self>) {
        let Some(chosen) = self.session.chosen() else {
            return;
        };
        let elements = &chosen.selection.elements;
        let offset = vertex_edit::Transform::moved([12.0, 12.0]);
        let elements = elements
            .iter()
            .map(|element| vertex_edit::transformed(element, offset))
            .collect();
        if let Some(page) = self.session.editor.index_of(chosen.selection.page) {
            self.session.paste(page, None, elements);
        }
        cx.notify();
    }

    pub fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let elements = item.metadata().map(|text| parse(text)).unwrap_or_default();
        if !elements.is_empty() {
            return self.place(elements, cx);
        }
        let mut files = vec![];
        let mut images = vec![];
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => images.push(image.bytes.clone()),
                ClipboardEntry::ExternalPaths(paths) => files.extend(paths.paths().to_vec()),
                ClipboardEntry::String(_) => {}
            }
        }
        if !files.is_empty() {
            return self.drop_files(files, window, cx);
        }
        let images: Vec<_> = images.into_iter().filter_map(image_of).collect();
        if !images.is_empty() {
            return self.place_images(images, cx);
        }
        if let Some(text) = item.text().filter(|text| !text.trim().is_empty()) {
            let options = &self.session.options;
            let text = Text {
                text: text.replace("\r\n", "\n"),
                font: options.font.clone(),
                size: options.font_size,
                x: 0.0,
                y: 0.0,
                color: options.text_color,
                audio: None,
            };
            self.place(vec![Element::Text(text)], cx);
        }
    }

    /// Puts elements into the middle of what is visible.
    pub fn place(&mut self, elements: Vec<Element>, cx: &mut Context<Self>) {
        self.finish_typing(cx);
        let (page, center) = self.center();
        self.session.paste(page, Some(center), elements);
        cx.notify();
    }

    fn place_images(&mut self, mut images: Vec<Element>, cx: &mut Context<Self>) {
        let page = &self.session.editor.pages()[self.current_page()];
        let (width, height) = (0.8 * page.width, 0.8 * page.height);
        for image in &mut images {
            if let Element::Image(Picture { rect, .. }) = image {
                let factor = (width / rect.right).min(height / rect.bottom).min(1.0);
                rect.right *= factor;
                rect.bottom *= factor;
            }
        }
        self.place(images, cx);
    }

    pub fn insert_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_file(window, cx, |shell, path, window, cx| {
            shell.insert_images(vec![path], window, cx);
        });
    }

    fn insert_images(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async move {
            let read = |path: PathBuf| {
                let image = std::fs::read(&path).ok().and_then(image_of);
                image.ok_or(path)
            };
            paths.into_iter().map(read).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let results = task.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                let mut images = vec![];
                for result in results {
                    match result {
                        Ok(image) => images.push(image),
                        Err(path) => {
                            let message = tr_with("Cannot read the image {}", path.display());
                            shell.notify_user(Notification::error(message), window, cx);
                        }
                    }
                }
                if !images.is_empty() {
                    shell.place_images(images, cx);
                }
            });
        })
        .detach();
    }
}
