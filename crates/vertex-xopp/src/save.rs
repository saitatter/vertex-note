// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::GzEncoder;

use crate::geometry::{self, FALLBACK_PART_ATTR, NAMESPACE_ATTR, NAMESPACE_URI};
use crate::load::DASHES;
use crate::model::*;

const FILE_VERSION: u32 = 4;
const HOMEPAGE: &str = "https://github.com/saitatter/vertex-note";

#[derive(Debug)]
pub enum SaveError {
    Io(PathBuf, io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self::Io(path, e) = self;
        write!(f, "Could not write \"{}\": {e}", path.display())
    }
}

impl std::error::Error for SaveError {}

/// Writes the document and its attachments.
///
/// Every file is replaced atomically, the document itself last: whatever goes wrong, the previous version survives.
pub fn save(document: &Document, path: &Path) -> Result<(), SaveError> {
    let (xml, attachments) = serialize(document, Some(path));
    for (name, data) in attachments {
        let path = attachment_path(path, &name);
        // Large ones would slow down frequent backups.
        if std::fs::read(&path).is_ok_and(|current| current == data) {
            continue;
        }
        replace_file(&path, data)?;
    }
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    let compressed = gzip.write_all(xml.as_bytes()).and_then(|()| gzip.finish());
    replace_file(
        path,
        &compressed.map_err(|e| SaveError::Io(path.into(), e))?,
    )
}

/// Writes a file next to the previous one, and only replaces that when nothing can go wrong anymore.
pub fn replace_file(path: &Path, data: &[u8]) -> Result<(), SaveError> {
    // Follow links instead of replacing them.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let mut temporary = target.as_os_str().to_owned();
    temporary.push(".tmp~");
    let temporary = PathBuf::from(temporary);
    let write = || {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        if let Ok(metadata) = std::fs::metadata(&target) {
            std::fs::set_permissions(&temporary, metadata.permissions())?;
        }
        std::fs::rename(&temporary, &target)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        SaveError::Io(path.into(), e)
    })
}

/// The uncompressed document.
pub fn to_xml(document: &Document) -> String {
    serialize(document, None).0
}

/// Like C's `%.8g`, the precision Xournal++ uses throughout the format.
fn number(value: f64) -> String {
    const DIGITS: i32 = 8;
    if value == 0.0 || !value.is_finite() {
        return "0".into();
    }
    let scientific = format!("{value:.*e}", DIGITS as usize - 1);
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let trim = |text: &str| match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => text.to_owned(),
    };
    if (-4..DIGITS).contains(&exponent) {
        trim(&format!("{value:.*}", (DIGITS - 1 - exponent) as usize))
    } else {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
    }
}

fn numbers(values: impl IntoIterator<Item = f64>) -> String {
    values.into_iter().map(number).collect::<Vec<_>>().join(" ")
}

fn escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\r' => out.push_str("&#13;"),
            // Not representable in XML 1.0, would make the file unreadable.
            '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            _ => out.push(c),
        }
    }
    out
}

struct Tag {
    name: &'static str,
    text: String,
}

impl Tag {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            text: format!("<{name}"),
        }
    }

    fn attr(mut self, name: &str, value: impl AsRef<str>) -> Self {
        let _ = write!(self.text, " {name}=\"{}\"", escape(value.as_ref(), true));
        self
    }

    fn attrs<N: AsRef<str>, V: AsRef<str>>(self, attrs: impl IntoIterator<Item = (N, V)>) -> Self {
        attrs
            .into_iter()
            .fold(self, |tag, (name, value)| tag.attr(name.as_ref(), value))
    }

    fn open(self, out: &mut String) {
        let _ = writeln!(out, "{}>", self.text);
    }

    fn empty(self, out: &mut String) {
        let _ = writeln!(out, "{}/>", self.text);
    }

    fn content(self, out: &mut String, escaped: &str) {
        let _ = writeln!(out, "{}>{escaped}</{}>", self.text, self.name);
    }
}

fn color(color: Color, alpha: u8) -> String {
    format!("#{:02x}{:02x}{:02x}{alpha:02x}", color.r, color.g, color.b)
}

fn rect(tag: Tag, rect: &Rect) -> Tag {
    tag.attr("left", number(rect.left))
        .attr("top", number(rect.top))
        .attr("right", number(rect.right))
        .attr("bottom", number(rect.bottom))
}

fn audio(tag: Tag, audio: &Option<Audio>, recordings: &Recordings) -> Tag {
    match audio {
        Some(audio) => tag
            .attr("ts", audio.timestamp_ms.to_string())
            .attr("fn", recordings.get(&*audio.file).unwrap_or(&audio.file)),
        None => tag,
    }
}

fn attachment_path(document: &Path, name: &str) -> PathBuf {
    let mut path = document.as_os_str().to_owned();
    path.push(".");
    path.push(name);
    path.into()
}

/// Names of the recordings within the document, and what elements refer to instead once it is saved.
type Recordings<'a> = HashMap<&'a str, String>;

type Attachments<'a> = Vec<(String, &'a [u8])>;

/// `path` is where the document will be. Elements cannot refer to embedded recordings without it.
fn serialize<'a>(document: &'a Document, path: Option<&Path>) -> (String, Attachments<'a>) {
    let mut out = String::from("<?xml version=\"1.0\" standalone=\"no\"?>\n");
    let mut attachments: Attachments = vec![];
    let mut recordings = Recordings::new();
    for recording in &document.recordings {
        let name = recording.name.rsplit(['/', '\\']).next();
        let mut name = name.unwrap_or_default().to_owned();
        while attachments.iter().any(|(other, _)| *other == name) {
            name.insert(0, '_');
        }
        if let Some(path) = path {
            let path = attachment_path(path, &name);
            let path = std::path::absolute(&path).unwrap_or(path);
            recordings.insert(&recording.name, file_name(&path));
        }
        attachments.push((name, recording.data.as_slice()));
    }
    Tag::new("xournal")
        .attr(NAMESPACE_ATTR, NAMESPACE_URI)
        .attr("creator", concat!("VertexNote ", env!("CARGO_PKG_VERSION")))
        .attr("fileversion", FILE_VERSION.to_string())
        .open(&mut out);
    let title = format!("VertexNote document - see {HOMEPAGE}");
    Tag::new("title").content(&mut out, &title);
    if let Some(preview) = &document.preview {
        Tag::new("preview").content(&mut out, &STANDARD.encode(preview));
    }

    let mut pdf_written = false;
    let mut images: Vec<(&BackgroundImage, usize)> = vec![];
    for (index, page) in document.pages.iter().enumerate() {
        Tag::new("page")
            .attr("width", number(page.width))
            .attr("height", number(page.height))
            .open(&mut out);
        let mut tag = Tag::new("background");
        if let Some(name) = &page.background_name {
            tag = tag.attr("name", name);
        }
        match &page.background {
            Background::Solid {
                color: paper,
                style,
                config,
            } => {
                tag = tag
                    .attr("type", "solid")
                    .attr("color", color(*paper, 0xff))
                    .attr("style", style.name());
                if !config.is_empty() {
                    tag = tag.attr("config", config);
                }
            }
            // The original Xournal depends on the order of these attributes.
            Background::Pdf { page } => {
                tag = tag.attr("type", "pdf");
                if let Some(pdf) = document.pdf.as_ref().filter(|_| !pdf_written) {
                    pdf_written = true;
                    let name = if pdf.attached {
                        "bg.pdf".into()
                    } else {
                        file_name(&pdf.path)
                    };
                    tag = tag
                        .attr("domain", domain(pdf.attached))
                        .attr("filename", &name);
                    if let (true, Some(data)) = (pdf.attached, &pdf.data) {
                        attachments.push((name, data.as_slice()));
                    }
                }
                tag = tag.attr("pageno", (page + 1).to_string());
            }
            Background::Image(image) => {
                tag = tag.attr("type", "pixmap");
                if let Some((_, first)) = images.iter().find(|(other, _)| *other == image) {
                    tag = tag
                        .attr("domain", "clone")
                        .attr("filename", first.to_string());
                } else {
                    images.push((image, index));
                    let name = match &image.data {
                        Some(data) if image.attached => {
                            let name = format!("bg_{}.png", attachments.len() + 1);
                            attachments.push((name.clone(), data.as_slice()));
                            name
                        }
                        _ => file_name(&image.path),
                    };
                    tag = tag
                        .attr("domain", domain(image.attached))
                        .attr("filename", name);
                }
            }
        }
        tag.empty(&mut out);

        for layer in &page.layers {
            let mut tag = Tag::new("layer");
            if let Some(name) = &layer.name {
                tag = tag.attr("name", name);
            }
            if layer.elements.is_empty() {
                tag.empty(&mut out);
                continue;
            }
            tag.open(&mut out);
            for element in &layer.elements {
                write_element(&mut out, element, &recordings);
            }
            out.push_str("</layer>\n");
        }
        if page.layers.is_empty() {
            Tag::new("layer").empty(&mut out);
        }
        out.push_str("</page>\n");
    }
    out.push_str("</xournal>\n");
    (out, attachments)
}

fn domain(attached: bool) -> &'static str {
    if attached { "attach" } else { "absolute" }
}

fn file_name(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn stroke_tag(stroke: &Stroke, recordings: &Recordings) -> Tag {
    let alpha = if stroke.tool == Tool::Highlighter {
        0x7f
    } else {
        0xff
    };
    let widths = std::iter::once(stroke.width).chain(stroke.widths.iter().copied());
    let mut tag = audio(
        Tag::new("stroke").attr("tool", stroke.tool.name()),
        &stroke.audio,
        recordings,
    )
    .attr("color", color(stroke.color, alpha))
    .attr("width", numbers(widths));
    if let Some(fill) = stroke.fill {
        tag = tag.attr("fill", fill.to_string());
    }
    tag = tag.attr("capStyle", stroke.cap.name());
    if !stroke.dashes.is_empty() {
        let named = DASHES.iter().find(|(_, dashes)| *dashes == stroke.dashes);
        tag = match named {
            Some((name, _)) => tag.attr("style", name),
            None => {
                let list: Vec<_> = stroke.dashes.iter().map(|d| format!("{d:.2}")).collect();
                tag.attr("style", format!("cust: {}", list.join(" ")))
            }
        };
    }
    tag
}

fn write_element(out: &mut String, element: &Element, recordings: &Recordings) {
    let points = |stroke: &Stroke| numbers(stroke.points.iter().flatten().copied());
    match element {
        Element::Stroke(stroke) => stroke_tag(stroke, recordings).content(out, &points(stroke)),
        Element::Text(text) => {
            let tag = Tag::new("text")
                .attr("font", &text.font)
                .attr("size", number(text.size))
                .attr("x", number(text.x))
                .attr("y", number(text.y))
                .attr("color", color(text.color, 0xff));
            audio(tag, &text.audio, recordings).content(out, &escape(&text.text, false));
        }
        Element::Image(image) => {
            rect(Tag::new("image"), &image.rect).content(out, &STANDARD.encode(&image.data));
        }
        Element::Tex(tex) => {
            let tag = rect(Tag::new("teximage").attr("text", &tex.source), &tex.rect);
            tag.content(out, &STANDARD.encode(&tex.data));
        }
        Element::Geometry(geometry) => {
            for (index, stroke) in geometry.fallback_strokes().iter().enumerate() {
                let tag = stroke_tag(stroke, recordings);
                let tag = match index {
                    0 => tag.attrs(geometry::attributes(&geometry.object)),
                    _ => tag.attr(FALLBACK_PART_ATTR, "true"),
                };
                tag.content(out, &points(stroke));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn numbers_match_printf_8g() {
        for (value, text) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (595.27559055, "595.27559"),
            (0.1 + 0.2, "0.3"),
            (-1.5, "-1.5"),
            (99999999.6, "1e+08"),
            (12345678.0, "12345678"),
            (0.0001, "0.0001"),
            (0.00001234, "1.234e-05"),
        ] {
            assert_eq!(number(value), text);
        }
    }
}
