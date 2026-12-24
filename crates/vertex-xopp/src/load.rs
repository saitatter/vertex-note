// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;
use std::fmt;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use flate2::read::MultiGzDecoder;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use zip::ZipArchive;

use crate::geometry::{self, FALLBACK_PART_ATTR, FORMAT_ATTR};
use crate::model::*;

/// Upper bound for decompressed content, as protection against archive bombs.
const MAX_CONTENT: u64 = 2 << 30;

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    /// Not a document at all; recoverable damage ends up in [`Loaded::warnings`].
    Invalid(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<io::Error> for LoadError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

#[derive(Debug)]
pub struct Loaded {
    pub document: Document,
    /// Everything that could not be read or had to be repaired.
    pub warnings: Vec<String>,
    /// Whether the file can be overwritten without losing anything the user might still need.
    pub safe_to_overwrite: bool,
}

pub fn load(path: &Path) -> Result<Loaded, LoadError> {
    load_bytes(&std::fs::read(path)?, path)
}

/// `path` is only used to locate files the document refers to.
pub fn load_bytes(bytes: &[u8], path: &Path) -> Result<Loaded, LoadError> {
    let mut archive = None;
    let mut version = None;
    let xml = if bytes.starts_with(&[0x1f, 0x8b]) {
        // Keep whatever could be decompressed, the parser recovers truncated documents.
        let mut xml = vec![];
        let result = MultiGzDecoder::new(bytes)
            .take(MAX_CONTENT)
            .read_to_end(&mut xml);
        if xml.is_empty() {
            result?;
        }
        xml
    } else if bytes.starts_with(b"PK") {
        let mut zip = ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| LoadError::Invalid(format!("Damaged archive: {e}")))?;
        let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).trim().to_owned();
        let mimetype = text(read_entry(&mut zip, "mimetype")?);
        if mimetype != "application/xournal++" {
            return Err(LoadError::Invalid(format!(
                "Unexpected mimetype \"{mimetype}\""
            )));
        }
        let info = text(read_entry(&mut zip, "META-INF/version")?);
        let current = info.lines().find_map(|line| line.strip_prefix("current="));
        version = current.and_then(|v| v.trim().parse().ok());
        if version.is_none() {
            return Err(LoadError::Invalid(format!(
                "Invalid version information \"{info}\""
            )));
        }
        let xml = read_entry(&mut zip, "content.xml")?;
        archive = Some(zip);
        xml
    } else {
        bytes.to_vec()
    };

    let mut loader = Loader {
        path,
        archive,
        version: version.unwrap_or(1),
        version_is_fixed: version.is_some(),
        document: None,
        stack: vec![],
        warnings: vec![],
        audio: None,
        pdf_seen: false,
    };
    loader.parse(&xml);

    let document = loader
        .document
        .filter(|d| !d.pages.is_empty())
        .ok_or_else(|| {
            LoadError::Invalid("This is not a document, or it does not contain any pages".into())
        })?;
    Ok(Loaded {
        safe_to_overwrite: loader.version > 1 && loader.warnings.is_empty(),
        document,
        warnings: loader.warnings,
    })
}

fn read_entry(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>, LoadError> {
    let invalid = |e: &dyn fmt::Display| LoadError::Invalid(format!("\"{name}\" in archive: {e}"));
    let entry = zip.by_name(name).map_err(|e| invalid(&e))?;
    let mut data = vec![];
    entry
        .take(MAX_CONTENT)
        .read_to_end(&mut data)
        .map_err(|e| invalid(&e))?;
    Ok(data)
}

struct Attrs(HashMap<String, String>);

impl Attrs {
    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    fn number(&self, name: &str, default: f64) -> f64 {
        self.get(name).and_then(parse_number).unwrap_or(default)
    }

    fn rect(&self) -> Rect {
        Rect {
            left: self.number("left", 0.0),
            top: self.number("top", 0.0),
            right: self.number("right", 0.0),
            bottom: self.number("bottom", 0.0),
        }
    }

    fn color(&self, default: Color, background: bool) -> Color {
        let Some(text) = self.get("color") else {
            return default;
        };
        if let Some(code) = text.strip_prefix('#') {
            // RRGGBBAA; the alpha channel follows from the tool.
            return u32::from_str_radix(code, 16).map_or(default, |v| Color::hex(v >> 8));
        }
        let named = if background { BACKGROUND_COLORS } else { &[] };
        let color = named.iter().chain(COLORS).find(|(name, _)| *name == text);
        color.map_or(default, |(_, rgb)| Color::hex(*rgb))
    }
}

const COLORS: &[(&str, u32)] = &[
    ("black", 0x000000),
    ("blue", 0x3333cc),
    ("red", 0xff0000),
    ("green", 0x008000),
    ("gray", 0x808080),
    ("lightblue", 0x00c0ff),
    ("lightgreen", 0x00ff00),
    ("magenta", 0xff00ff),
    ("orange", 0xff8000),
    ("yellow", 0xffff00),
    ("white", 0xffffff),
];

const BACKGROUND_COLORS: &[(&str, u32)] = &[
    ("blue", 0xa0e8ff),
    ("pink", 0xffc0d4),
    ("green", 0x80ffc0),
    ("orange", 0xffc080),
    ("yellow", 0xffff80),
];

fn parse_number(text: &str) -> Option<f64> {
    text.trim().parse().ok().filter(|v: &f64| v.is_finite())
}

/// Old versions wrote integers like `2ll`.
fn parse_integer(text: &str) -> Option<u64> {
    let text = text.trim();
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    text[..end].parse().ok()
}

/// Invisible segments have no pressure, which old versions also wrote as `nan` and `-nan`.
fn parse_pressures<'a>(words: impl Iterator<Item = &'a str>) -> Vec<f64> {
    let parse = |word: &str| {
        if word.ends_with("nan") {
            Some(0.0)
        } else {
            parse_number(word)
        }
    };
    words.map_while(parse).collect()
}

/// Leading numbers of a whitespace separated list, and whether all of it was valid.
fn parse_numbers(text: &str) -> (Vec<f64>, bool) {
    let mut numbers = vec![];
    for word in text.split_ascii_whitespace() {
        match parse_number(word) {
            Some(number) => numbers.push(number),
            None => return (numbers, false),
        }
    }
    (numbers, true)
}

/// An open tag. Elements are attached to their parent once the tag is closed.
enum Node {
    Document,
    Title,
    Preview(String),
    Page(Page),
    Leaf,
    Layer(Layer),
    Stroke {
        stroke: Stroke,
        geometry: Option<Box<vertex_geometry::GeometryObject>>,
        text: String,
    },
    /// Redundant fallback stroke of a geometry object.
    Skipped,
    Text(Text),
    Image {
        rect: Rect,
        tex: Option<String>,
        base64: String,
        data: Vec<u8>,
    },
    Unknown,
}

struct Loader<'a> {
    path: &'a Path,
    archive: Option<ZipArchive<Cursor<&'a [u8]>>>,
    version: u32,
    version_is_fixed: bool,
    document: Option<Document>,
    stack: Vec<Node>,
    warnings: Vec<String>,
    /// Pending `<timestamp>` tag of old files.
    audio: Option<Audio>,
    pdf_seen: bool,
}

impl Loader<'_> {
    fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }

    fn parse(&mut self, xml: &[u8]) {
        let text = String::from_utf8_lossy(xml);
        if matches!(text, std::borrow::Cow::Owned(_)) {
            self.warn("The document contains invalid UTF-8");
        }
        let mut reader = quick_xml::Reader::from_str(&text);
        let error = loop {
            match reader.read_event() {
                Ok(Event::Start(tag)) => self.open(&tag),
                Ok(Event::Empty(tag)) => {
                    self.open(&tag);
                    self.close();
                }
                Ok(Event::End(_)) => self.close(),
                Ok(Event::Text(text)) => self.text(&text.xml10_content()),
                Ok(Event::CData(text)) => self.text(&text.xml10_content()),
                Ok(Event::GeneralRef(entity)) => match resolve(&entity) {
                    Some(c) => self.text(c.encode_utf8(&mut [0; 4])),
                    None => self.warn("Ignoring an unknown entity"),
                },
                Ok(Event::Eof) if self.stack.is_empty() => return,
                Ok(Event::Eof) => break "unexpected end of file".to_owned(),
                Ok(_) => {}
                Err(e) => break e.to_string(),
            }
        };
        self.warn(format!(
            "The document is damaged, everything after the damaged part is missing: {error}"
        ));
        while !self.stack.is_empty() {
            self.close();
        }
    }

    fn open(&mut self, tag: &BytesStart) {
        let mut attrs = Attrs(HashMap::new());
        for attr in tag.attributes().with_checks(false).flatten() {
            if let Ok(value) = attr.normalized_value(XmlVersion::Implicit1_0) {
                attrs
                    .0
                    .insert(attr.key.as_ref().to_owned(), value.into_owned());
            }
        }
        let node = self.node(tag.name().as_ref(), &attrs);
        self.stack.push(node);
    }

    fn node(&mut self, name: &str, attrs: &Attrs) -> Node {
        let parent = self
            .stack
            .iter()
            .rfind(|node| !matches!(node, Node::Unknown));
        match (parent, name) {
            (None, _) if self.stack.is_empty() => self.document_node(name, attrs),
            (Some(Node::Document), "title") => Node::Title,
            (Some(Node::Document), "preview") => Node::Preview(String::new()),
            (Some(Node::Document), "audio") => {
                if let Some(name) = attrs.get("fn")
                    && let Some(data) = self.attachment(name)
                {
                    let recording = Recording {
                        name: name.to_owned(),
                        data: Arc::new(data),
                    };
                    self.document
                        .get_or_insert_default()
                        .recordings
                        .push(recording);
                }
                Node::Leaf
            }
            (Some(Node::Document), "page") => Node::Page(Page {
                width: attrs.number("width", 595.275591),
                height: attrs.number("height", 841.889764),
                background: Background::Solid {
                    color: Color::WHITE,
                    style: PaperStyle::Plain,
                    config: String::new(),
                },
                background_name: None,
                background_visible: true,
                layers: vec![],
            }),
            (Some(Node::Page(_)), "background") => {
                let background = self.background(attrs);
                if let Some(Node::Page(page)) = self
                    .stack
                    .iter_mut()
                    .rfind(|node| !matches!(node, Node::Unknown))
                {
                    page.background_name = attrs.get("name").map(str::to_owned);
                    if let Some(background) = background {
                        page.background = background;
                    }
                }
                Node::Leaf
            }
            (Some(Node::Page(_)), "layer") => Node::Layer(Layer {
                name: attrs.get("name").map(str::to_owned),
                ..Layer::default()
            }),
            (Some(Node::Layer(_)), "timestamp") => {
                self.audio = self.audio(attrs);
                Node::Leaf
            }
            (Some(Node::Layer(_)), "stroke") => self.stroke(attrs),
            (Some(Node::Layer(_)), "text") => Node::Text(Text {
                text: String::new(),
                font: attrs.get("font").unwrap_or("Sans").to_owned(),
                size: attrs.number("size", 12.0),
                x: attrs.number("x", 0.0),
                y: attrs.number("y", 0.0),
                color: attrs.color(Color::BLACK, false),
                audio: self.audio(attrs),
            }),
            (Some(Node::Layer(_)), "image" | "teximage") => {
                let tex = (name == "teximage").then(|| attrs.get("text").unwrap_or("").to_owned());
                Node::Image {
                    rect: attrs.rect(),
                    tex,
                    base64: String::new(),
                    data: vec![],
                }
            }
            (Some(Node::Image { .. }), "attachment") => {
                let attachment = self.attachment(attrs.get("path").unwrap_or(""));
                if let (Some(bytes), Some(Node::Image { data, .. })) =
                    (attachment, self.stack.last_mut())
                {
                    *data = bytes;
                }
                Node::Leaf
            }
            _ => {
                self.warn(format!("Ignoring unexpected <{name}>"));
                Node::Unknown
            }
        }
    }

    fn document_node(&mut self, name: &str, attrs: &Attrs) -> Node {
        let version = attrs.get("version");
        let creator = match name {
            "MrWriter" => format!("MrWriter {}", version.unwrap_or("")),
            _ => match (attrs.get("creator"), version) {
                (Some(creator), _) => creator.to_owned(),
                (None, Some(version)) => format!("Xournal {version}"),
                (None, None) => "Unknown".into(),
            },
        };
        if !self.version_is_fixed && name == "xournal" {
            let version = attrs.get("fileversion").and_then(|v| v.trim().parse().ok());
            self.version = version.unwrap_or(1);
        }
        self.document.get_or_insert_default().creator = creator;
        Node::Document
    }

    fn background(&mut self, attrs: &Attrs) -> Option<Background> {
        let domain = attrs.get("domain").unwrap_or("absolute");
        let attached = domain == "attach";
        let filename = attrs.get("filename").unwrap_or("");
        match attrs.get("type") {
            Some("solid") => Some(Background::Solid {
                color: attrs.color(Color::WHITE, true),
                style: PaperStyle::from_name(attrs.get("style").unwrap_or("")),
                config: attrs.get("config").unwrap_or("").to_owned(),
            }),
            Some("pixmap") if domain == "clone" => {
                let source = filename.parse().ok().and_then(|index: usize| {
                    let pages = &self.document.as_ref()?.pages;
                    Some(pages.get(index)?.background.clone())
                });
                if source.is_none() {
                    self.warn(format!("Background refers to the missing page {filename}"));
                }
                source
            }
            Some("pixmap") => {
                let data = self.referenced_file(filename, attached).map(Arc::new);
                Some(Background::Image(BackgroundImage {
                    path: filename.into(),
                    attached,
                    data,
                }))
            }
            Some("pdf") => {
                if !self.pdf_seen && !filename.is_empty() {
                    self.pdf_seen = true;
                    let data = self.referenced_file(filename, attached).map(Arc::new);
                    let pdf = PdfSource {
                        path: filename.into(),
                        attached,
                        data,
                    };
                    self.document.get_or_insert_default().pdf = Some(pdf);
                }
                let page = attrs
                    .get("pageno")
                    .and_then(parse_integer)
                    .and_then(|v| usize::try_from(v).ok());
                Some(Background::Pdf {
                    page: page.unwrap_or(1).saturating_sub(1),
                })
            }
            _ => {
                self.warn("Ignoring a background of unknown type");
                None
            }
        }
    }

    fn referenced_file(&mut self, filename: &str, attached: bool) -> Option<Vec<u8>> {
        if attached && self.archive.is_some() {
            return self.attachment(filename);
        }
        let path = if attached {
            let mut path = self.path.as_os_str().to_owned();
            path.push(".");
            path.push(filename);
            PathBuf::from(path)
        } else {
            self.path.parent().unwrap_or(Path::new("")).join(filename)
        };
        std::fs::read(&path)
            .inspect_err(|e| self.warn(format!("Could not read \"{}\": {e}", path.display())))
            .ok()
    }

    fn attachment(&mut self, name: &str) -> Option<Vec<u8>> {
        let result = match &mut self.archive {
            Some(archive) => read_entry(archive, name).map_err(|e| e.to_string()),
            None => Err(format!("\"{name}\" is not part of the document")),
        };
        result.inspect_err(|e| self.warn(e.as_str())).ok()
    }

    fn audio(&mut self, attrs: &Attrs) -> Option<Audio> {
        let pending = self.audio.take();
        let Some(file) = attrs.get("fn").filter(|file| !file.is_empty()) else {
            return pending;
        };
        let timestamp = attrs.get("ts").and_then(parse_integer).unwrap_or(0);
        // Seconds up to version 3.
        let unit = if self.version < 4 { 1000 } else { 1 };
        Some(Audio {
            file: file.to_owned(),
            timestamp_ms: timestamp.saturating_mul(unit),
        })
    }

    fn stroke(&mut self, attrs: &Attrs) -> Node {
        if attrs.get(FALLBACK_PART_ATTR).is_some() {
            return Node::Skipped;
        }
        let mut words = attrs.get("width").unwrap_or("1").split_ascii_whitespace();
        let width = words.next().and_then(parse_number).unwrap_or(1.0);
        let widths = match attrs.get("pressures") {
            Some(pressures) => parse_pressures(pressures.split_ascii_whitespace()),
            None => parse_pressures(words),
        };
        let geometry = attrs.get(FORMAT_ATTR).and_then(|_| {
            geometry::parse(|name| attrs.get(name))
                .inspect_err(|e| self.warn(format!("Geometry was loaded as plain stroke: {e}")))
                .ok()
        });
        let stroke = Stroke {
            tool: Tool::from_name(attrs.get("tool").unwrap_or("")),
            color: attrs.color(Color::BLACK, false),
            width,
            widths,
            points: vec![],
            fill: attrs.get("fill").and_then(|v| v.trim().parse().ok()),
            cap: Cap::from_name(attrs.get("capStyle").unwrap_or("")),
            dashes: parse_dashes(attrs.get("style").unwrap_or("")),
            audio: self.audio(attrs),
        };
        Node::Stroke {
            stroke,
            geometry: geometry.map(Box::new),
            text: String::new(),
        }
    }

    fn text(&mut self, content: &str) {
        match self.stack.last_mut() {
            Some(Node::Text(text)) => text.text.push_str(content),
            Some(Node::Stroke { text, .. }) => text.push_str(content),
            Some(Node::Image { base64, .. } | Node::Preview(base64)) => base64.push_str(content),
            Some(Node::Title | Node::Unknown | Node::Skipped) | None => {}
            Some(_) if content.trim().is_empty() => {}
            Some(_) => self.warn(format!(
                "Ignoring unexpected text \"{:.20}\"",
                content.trim()
            )),
        }
    }

    fn decode(&mut self, base64: &str) -> Vec<u8> {
        let compact: String = base64.split_ascii_whitespace().collect();
        BASE64.decode(compact).unwrap_or_else(|e| {
            self.warn(format!("Damaged image data: {e}"));
            vec![]
        })
    }

    fn close(&mut self) {
        match self.stack.pop() {
            Some(Node::Preview(base64)) => {
                // Regenerated on save, hence not worth a warning.
                let compact: String = base64.split_ascii_whitespace().collect();
                let data = BASE64.decode(compact).ok().filter(|data| !data.is_empty());
                self.document.get_or_insert_default().preview = data;
            }
            Some(Node::Page(mut page)) => {
                if page.layers.is_empty() {
                    page.layers.push(Layer::default());
                }
                self.document.get_or_insert_default().pages.push(page);
            }
            Some(Node::Layer(layer)) => {
                if let Some(Node::Page(page)) = self
                    .stack
                    .iter_mut()
                    .rfind(|node| !matches!(node, Node::Unknown))
                {
                    page.layers.push(layer);
                }
            }
            Some(Node::Stroke {
                stroke,
                geometry: Some(object),
                ..
            }) => {
                let (color, width) = (stroke.color, stroke.width);
                self.add([Element::Geometry(Geometry {
                    object: *object,
                    color,
                    width,
                })]);
            }
            Some(Node::Stroke {
                stroke,
                geometry: None,
                text,
            }) => {
                let strokes = self.finish_stroke(stroke, &text);
                self.add(strokes.into_iter().map(Element::Stroke));
            }
            Some(Node::Text(text)) if !text.text.is_empty() => self.add([Element::Text(text)]),
            Some(Node::Image {
                rect,
                tex,
                base64,
                mut data,
            }) => {
                if data.is_empty() {
                    data = self.decode(&base64);
                }
                match tex {
                    Some(source) => self.add([Element::Tex(Tex { rect, source, data })]),
                    None if data.is_empty() => self.warn("Ignoring an image without data"),
                    None => self.add([Element::Image(Image { rect, data })]),
                }
            }
            _ => {}
        }
    }

    fn add(&mut self, elements: impl IntoIterator<Item = Element>) {
        if let Some(Node::Layer(layer)) = self
            .stack
            .iter_mut()
            .rfind(|node| !matches!(node, Node::Unknown))
        {
            layer.elements.extend(elements.into_iter().map(Arc::new));
        }
    }

    fn finish_stroke(&mut self, mut stroke: Stroke, text: &str) -> Vec<Stroke> {
        let (numbers, valid) = parse_numbers(text);
        let (pairs, rest) = numbers.as_chunks::<2>();
        stroke.points = pairs.to_vec();
        if !valid || !rest.is_empty() {
            self.warn("A stroke contains invalid coordinates and was cut short");
        }
        if !stroke.widths.is_empty() && stroke.widths.len() + 1 != stroke.points.len() {
            self.warn(format!(
                "A stroke has {} points but {} pressure values",
                stroke.points.len(),
                stroke.widths.len()
            ));
            stroke.points.truncate(stroke.widths.len() + 1);
            stroke
                .widths
                .truncate(stroke.points.len().saturating_sub(1));
        }
        if stroke.points.len() < 2 {
            // Cannot be drawn. Old versions wrote such strokes, so they are no sign of damage.
            return vec![];
        }
        if stroke.widths.iter().all(|w| *w > 0.0) {
            return vec![stroke];
        }

        // Old versions wrote invisible segments without pressure. Keep the visible runs only.
        let mut runs = vec![];
        let mut start = 0;
        while start < stroke.widths.len() {
            let length = stroke.widths[start..]
                .iter()
                .take_while(|w| **w > 0.0)
                .count();
            if length > 0 {
                runs.push(Stroke {
                    points: stroke.points[start..=start + length].to_vec(),
                    widths: stroke.widths[start..start + length].to_vec(),
                    ..stroke.clone()
                });
            }
            start += length + 1;
        }
        runs
    }
}

fn resolve(entity: &quick_xml::events::BytesRef) -> Option<char> {
    if let Ok(Some(c)) = entity.resolve_char_ref() {
        return Some(c);
    }
    match entity.as_ref() {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => None,
    }
}

pub(crate) const DASHES: [(&str, &[f64]); 3] = [
    ("dash", &[6.0, 3.0]),
    ("dashdot", &[6.0, 3.0, 0.5, 3.0]),
    ("dot", &[0.5, 3.0]),
];

fn parse_dashes(style: &str) -> Vec<f64> {
    if let Some((_, dashes)) = DASHES.iter().find(|(name, _)| *name == style) {
        return dashes.to_vec();
    }
    style
        .strip_prefix("cust: ")
        .map_or(vec![], |list| parse_numbers(list).0)
}

macro_rules! names {
    ($type:ty { $($variant:ident = $name:literal),* $(,)? }) => {
        impl $type {
            pub fn from_name(name: &str) -> Self {
                match name { $($name => Self::$variant,)* _ => Self::default() }
            }
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),* }
            }
        }
    };
}
names!(Tool { Pen = "pen", Eraser = "eraser", Highlighter = "highlighter" });
names!(Cap { Round = "round", Butt = "butt", Square = "square" });
names!(PaperStyle {
    Plain = "plain", Ruled = "ruled", Lined = "lined", Staves = "staves", Graph = "graph",
    Dotted = "dotted", IsoDotted = "isodotted", IsoGraph = "isograph",
});
