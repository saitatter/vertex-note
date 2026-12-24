// SPDX-License-Identifier: AGPL-3.0-or-later
//! Writing pages in other formats.

use std::path::{Path, PathBuf};

use gpui::*;
use gpui_component::input::{Input, InputState};
use vertex_xopp::{Document, replace_file};

use crate::dialogs::{Choice, number, row};
use crate::language::{tr, tr_with};
use crate::shell::Shell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Pdf,
    Png,
    Svg,
}

impl Format {
    const ALL: [Self; 3] = [Self::Pdf, Self::Png, Self::Svg];

    fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Png => "png",
            Self::Svg => "svg",
        }
    }
}

struct Job {
    document: Document,
    format: Format,
    pages: Vec<usize>,
    /// Pixels per inch.
    resolution: f64,
}

/// One file per page, unless the format can contain several.
fn files(job: &Job, path: &Path) -> Vec<(usize, PathBuf)> {
    if job.format == Format::Pdf || job.pages.len() == 1 {
        return vec![(job.pages[0], path.to_owned())];
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = job.format.extension();
    let numbered = job.pages.iter().map(|page| {
        let name = format!("{stem}-{}.{extension}", page + 1);
        (*page, path.with_file_name(name))
    });
    numbered.collect()
}

fn export(job: &Job, path: &Path) -> Result<(), String> {
    let files = files(job, path);
    // Only replacing the chosen file was agreed to.
    for (_, file) in &files {
        if file != path && file.exists() {
            return Err(tr_with("{} exists already", file.display()).into());
        }
    }
    for (page, file) in files {
        let data = match job.format {
            Format::Pdf => vertex_export::pdf(&job.document, &job.pages),
            Format::Png => vertex_export::png(&job.document, page, (job.resolution / 72.0) as f32),
            Format::Svg => vertex_export::svg(&job.document, page).map(String::into_bytes),
        };
        let data = data.map_err(|error| error.to_string())?;
        replace_file(&file, &data).map_err(|error| error.to_string())?;
    }
    Ok(())
}

impl Shell {
    pub fn show_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let names = [
            tr("PDF document"),
            tr("Images (PNG)"),
            tr("Vector graphics (SVG)"),
        ];
        let format = Choice::new("format", names, Some(0), cx);
        let count = self.session.editor.pages().len();
        let all = if count > 1 {
            format!("1-{count}")
        } else {
            "1".to_owned()
        };
        let pages = cx.new(|cx| InputState::new(window, cx).default_value(all));
        let resolution = cx.new(|cx| InputState::new(window, cx).default_value("150"));
        let fields = (format.clone(), pages.clone(), resolution.clone());
        self.ask(
            tr("Export"),
            move |cx| {
                let (format, pages, resolution) = &fields;
                let mut rows = vec![
                    row(tr("Format"), format.button(cx)),
                    row(tr("Pages"), Input::new(pages)),
                ];
                if Format::ALL[format.get(cx)] == Format::Png {
                    rows.push(row(tr("Pixels per inch"), Input::new(resolution)));
                }
                rows.into_iter()
                    .map(IntoElement::into_any_element)
                    .collect()
            },
            move |shell, window, cx| {
                let count = shell.session.editor.pages().len();
                let pages = vertex_export::parse_pages(&pages.read(cx).value(), count);
                let resolution = number(&resolution, cx);
                let resolution = resolution.filter(|value| (10.0..=2400.0).contains(value));
                let (Some(pages), Some(resolution)) = (pages, resolution) else {
                    return false;
                };
                let job = Job {
                    document: shell.session.editor.document().clone(),
                    format: Format::ALL[format.get(cx)],
                    pages,
                    resolution,
                };
                shell.export(job, window, cx);
                true
            },
            window,
            cx,
        );
    }

    fn export(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let extension = job.format.extension();
        let choice = self.prompt_for_file(extension, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(mut path) = choice.await else {
                return;
            };
            if !crate::files::has_extension(&path, extension) {
                path.as_mut_os_string().push(format!(".{extension}"));
            }
            let start = |shell: &mut Self, cx: &mut Context<Self>| {
                shell.status = tr("Exporting");
                cx.notify();
            };
            let _ = this.update(cx, start);
            let target = path.clone();
            let work = cx
                .background_executor()
                .spawn(async move { export(&job, &target) });
            let result = work.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                match result {
                    Ok(()) => shell.status = tr_with("Exported {}", path.display()),
                    Err(error) => {
                        shell.status = "".into();
                        let message = tr_with("Cannot export {}", path.display());
                        shell.show_error(format!("{message}\n{error}"), window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Format, Job, export};
    use vertex_xopp::Document;

    #[test]
    fn images_get_numbers_and_replace_nothing_else() {
        let directory = std::env::temp_dir().join(format!("vertex-export-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let mut job = Job {
            document: Document {
                pages: vec![vertex_xopp::Page::default(); 3],
                ..Document::default()
            },
            format: Format::Svg,
            pages: vec![0, 2],
            resolution: 72.0,
        };
        let path = directory.join("note.svg");
        export(&job, &path).unwrap();
        assert!(directory.join("note-1.svg").exists() && directory.join("note-3.svg").exists());
        assert!(!path.exists());
        assert!(export(&job, &path).is_err());
        job.pages = vec![1];
        export(&job, &path).unwrap();
        export(&job, &path).unwrap();
        job.format = Format::Pdf;
        job.pages = vec![0, 1, 2];
        let pdf = directory.join("note.pdf");
        export(&job, &pdf).unwrap();
        assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF"));
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
