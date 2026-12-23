// SPDX-License-Identifier: GPL-3.0-or-later
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vertex_geometry::{ConstraintKind, EdgeKind, GeometryObject, ObjectId, Vec2};
use vertex_xopp::*;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/files")
        .join(name)
}

fn open(name: &str) -> Loaded {
    load(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn all_documents(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all_documents(&path, found);
        } else if path.extension().is_some_and(|e| e == "xopp" || e == "xoj") {
            found.push(path);
        }
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vertex-xopp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn elements(document: &Document) -> impl Iterator<Item = &Element> {
    document
        .pages
        .iter()
        .flat_map(|p| &p.layers)
        .flat_map(|l| &l.elements)
        .map(|element| &**element)
}

fn wrap(content: &str) -> String {
    format!(
        "<xournal creator=\"t\" fileversion=\"4\"><page width=\"10\" height=\"20\">\
         <background type=\"solid\" color=\"#ffffffff\" style=\"plain\"/><layer>{content}</layer></page></xournal>"
    )
}

fn parse(xml: &str) -> Loaded {
    load_bytes(xml.as_bytes(), Path::new("test.xopp")).unwrap()
}

/// Returns whether the file is a document at all.
fn round_trip(path: &Path) -> bool {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let first = match load(path) {
        Ok(first) => first,
        // Only made for the thumbnailer, these are no documents.
        Err(LoadError::Invalid(_)) if name.starts_with("preview-test") => return false,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    let once = to_xml(&first.document);
    let second = load_bytes(once.as_bytes(), path).unwrap().document;
    // Not assert_eq: the documents are megabytes large.
    assert!(once == to_xml(&second), "{} changed", path.display());
    assert_eq!(elements(&first.document).count(), elements(&second).count());
    true
}

#[test]
fn every_fixture_survives_a_round_trip() {
    let mut paths = vec![];
    all_documents(&fixture(""), &mut paths);
    assert!(paths.len() > 35, "fixtures are missing");
    let loaded: usize = std::thread::scope(|scope| {
        let threads: Vec<_> = paths
            .iter()
            .map(|p| scope.spawn(|| round_trip(p)))
            .collect();
        threads
            .into_iter()
            .map(|t| usize::from(t.join().unwrap()))
            .sum()
    });
    assert!(loaded > 30, "only {loaded} documents could be read");
}

#[test]
fn reads_layers_text_and_pages() {
    let document = open("packaged_xopp/layer.xopp").document;
    assert_eq!(document.pages.len(), 1);
    assert!(document.pages[0].layers.len() > 1);

    let document = open("packaged_xopp/pages.xopp").document;
    let styles: Vec<_> = document.pages.iter().map(|p| &p.background).collect();
    assert!(styles.iter().any(|b| matches!(
        b,
        Background::Solid {
            style: PaperStyle::Graph,
            ..
        }
    )));
}

#[test]
fn zip_and_gzip_variants_agree() {
    for name in ["imgAttachment", "stroke", "pdfBackground", "imgBackground"] {
        let old = open(&format!("packaged_xopp/{name}/old.xopp")).document;
        let new = open(&format!("packaged_xopp/{name}/new.xopp")).document;
        assert_eq!(old.pages.len(), new.pages.len(), "{name}");
        assert_eq!(elements(&old).count(), elements(&new).count(), "{name}");
        let data = |d: &Document| d.pdf.as_ref().map(|pdf| pdf.data.is_some());
        assert_eq!(data(&old), data(&new), "{name}");
    }
}

#[test]
fn attachments_are_written_next_to_the_document() {
    let dir = temp_dir("attachments");
    for name in ["pdfBackground", "imgBackground"] {
        let original = open(&format!("packaged_xopp/{name}/old.xopp")).document;
        let target = dir.join(format!("{name}.xopp"));
        save(&original, &target).unwrap();
        let copy = load(&target).unwrap();
        assert_eq!(copy.warnings, Vec::<String>::new());
        assert!(copy.safe_to_overwrite);
        let pdf = |d: &Document| d.pdf.as_ref().and_then(|pdf| pdf.data.clone());
        assert_eq!(pdf(&copy.document), pdf(&original));
        assert_eq!(copy.document.pages.len(), original.pages.len());
    }
    let leftovers = std::fs::read_dir(&dir).unwrap();
    assert!(
        leftovers
            .flatten()
            .all(|f| !f.file_name().to_string_lossy().ends_with('~'))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_saves_keep_the_previous_version() {
    let dir = temp_dir("atomic");
    let target = dir.join("note.xopp");
    save(&open("load/strokes.xopp").document, &target).unwrap();
    let before = std::fs::read(&target).unwrap();
    // Occupies the name of the temporary file.
    std::fs::create_dir(dir.join("note.xopp.tmp~")).unwrap();
    assert!(save(&open("load/text.xopp").document, &target).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recordings_are_kept() {
    let audio = |document: &Document| match elements(document).next() {
        Some(Element::Stroke(stroke)) => stroke.audio.clone().unwrap(),
        _ => panic!(),
    };
    let original = open("packaged_xopp/audioAttachment/new.xopp");
    assert_eq!(original.warnings, Vec::<String>::new());
    assert!(original.safe_to_overwrite);
    let contents = std::fs::read(fixture("packaged_xopp/audioAttachment/test.ogg")).unwrap();
    assert_eq!(*original.document.recordings[0].data, contents);
    assert_eq!(audio(&original.document).file, "attachments/test.ogg");

    let dir = temp_dir("recordings");
    save(&original.document, &dir.join("a.xopp")).unwrap();
    let copy = load(&dir.join("a.xopp")).unwrap();
    let file = audio(&copy.document).file;
    assert_eq!(Path::new(&file), dir.join("a.xopp.test.ogg"));
    assert_eq!(std::fs::read(file).unwrap(), contents);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy_and_damaged_files_are_never_overwritten() {
    assert!(open("load/strokes.xopp").safe_to_overwrite);
    let legacy = wrap("").replace("creator=\"t\" fileversion=\"4\"", "version=\"0.4.8\"");
    let legacy = parse(&legacy);
    assert!(!legacy.safe_to_overwrite && legacy.warnings.is_empty());
    assert_eq!(legacy.document.creator, "Xournal 0.4.8");

    let xml = wrap("<stroke tool=\"pen\" color=\"black\" width=\"1\">1 2 3 4</stroke>");
    let cut = &xml[..xml.find("</layer>").unwrap()];
    let loaded = parse(cut);
    assert!(!loaded.safe_to_overwrite && loaded.warnings.len() == 1);
    assert_eq!(elements(&loaded.document).count(), 1);
}

#[test]
fn garbage_is_rejected() {
    for bytes in [
        &b""[..],
        b"hello",
        b"PK\x03\x04broken",
        b"\x1f\x8bbroken",
        b"%PDF-1.7",
        b"<xournal/>",
    ] {
        assert!(load_bytes(bytes, Path::new("x.xopp")).is_err(), "{bytes:?}");
    }
}

#[test]
fn text_keeps_special_characters() {
    let text = "a < b && \"c\"\n\tnoti\u{21b}e \u{1f600} ]]>";
    let mut document = parse(&wrap(
        "<text font=\"Sans\" size=\"12\" x=\"0\" y=\"0\" color=\"red\">x</text>",
    ))
    .document;
    let element = Arc::make_mut(&mut document.pages[0].layers[0].elements[0]);
    let Element::Text(element) = element else {
        panic!()
    };
    element.text = text.into();
    element.font = "A \"quoted\" & <font>".into();
    document.pages[0].layers[0].name = Some("L\u{103}yer\n2".into());
    assert_eq!(parse(&to_xml(&document)).document.pages, document.pages);
}

#[test]
fn invisible_segments_split_strokes() {
    let loaded = parse(&wrap(
        "<stroke tool=\"pen\" color=\"#ff0000ff\" width=\"1 2 0 3 4\">0 0 1 0 2 0 3 0 4 0</stroke>",
    ));
    let strokes: Vec<_> = elements(&loaded.document)
        .map(|e| match e {
            Element::Stroke(s) => (s.points.len(), s.widths.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(strokes, [(2, vec![2.0]), (3, vec![3.0, 4.0])]);
}

#[test]
fn quirks_of_old_versions_are_understood() {
    let loaded = parse(&wrap(
        "<stroke tool=\"pen\" color=\"#ff0000ff\" width=\"1 nan 2 -nan 3\">0 0 1 0 2 0 3 0 4 0</stroke>",
    ));
    let widths = elements(&loaded.document).map(|e| match e {
        Element::Stroke(s) => s.widths.clone(),
        other => panic!("{other:?}"),
    });
    assert_eq!(widths.collect::<Vec<_>>(), [[2.0], [3.0]]);

    // Contains `pageno="2ll"`.
    let document = open("packaged_xopp/pdfBackground/new.xopp").document;
    let pages: Vec<_> = document
        .pages
        .iter()
        .map(|p| p.background.clone())
        .collect();
    assert_eq!(pages, [0, 1].map(|page| Background::Pdf { page }));
}

fn geometry_document() -> Document {
    let mut object = GeometryObject::new(ObjectId(42));
    let points = [(0.1, 0.2), (30.0, 0.0), (0.0, 1.0 / 3.0)];
    let v = points.map(|(x, y)| object.add_vertex(Vec2::new(x, y)));
    let line = object.add_line(v[0], v[1]).unwrap();
    object
        .add_edge(EdgeKind::Arc, v[1], v[2], vec![v[0]])
        .unwrap();
    object.add_face(v.to_vec(), 90).unwrap();
    object
        .add_constraint(
            ConstraintKind::FixedLength,
            v[..2].to_vec(),
            vec![line],
            29.9,
        )
        .unwrap();
    let mut document = parse(&wrap("")).document;
    let geometry = Geometry {
        object,
        color: Color::hex(0x123456),
        width: 1.5,
    };
    document.pages[0].layers[0]
        .elements
        .push(Arc::new(Element::Geometry(geometry)));
    document
}

#[test]
fn geometry_round_trips_exactly_and_has_fallbacks() {
    let document = geometry_document();
    let xml = to_xml(&document);
    assert_eq!(xml.matches("<stroke ").count(), 3);
    let loaded = parse(&xml);
    assert_eq!(loaded.warnings, Vec::<String>::new());
    assert_eq!(loaded.document.pages, document.pages);
}

#[test]
fn inconsistent_geometry_falls_back_to_the_stroke() {
    let xml = to_xml(&geometry_document());
    let broken = xml.replacen(
        "vertexnote:edges=\"1,line,1,2",
        "vertexnote:edges=\"1,line,1,99",
        1,
    );
    assert_ne!(xml, broken);
    let loaded = parse(&broken);
    assert_eq!(loaded.warnings.len(), 1);
    assert!(!loaded.safe_to_overwrite);
    assert!(matches!(
        elements(&loaded.document).next(),
        Some(Element::Stroke(_))
    ));
}

#[test]
fn four_field_vertices_of_old_versions_are_understood() {
    let loaded = parse(&wrap(
        "<stroke tool=\"pen\" color=\"#000000ff\" width=\"1\" vertexnote:format=\"geometry-v1\" \
         vertexnote:object-id=\"7\" vertexnote:vertices=\"1,0,0,1;2,5,5,1\" vertexnote:edges=\"1,line,1,2,\" \
         vertexnote:constraints=\"\">0 0 5 5</stroke>",
    ));
    let Some(Element::Geometry(geometry)) = elements(&loaded.document).next() else {
        panic!()
    };
    assert_eq!(
        (
            geometry.object.vertices().len(),
            geometry.object.edges().len()
        ),
        (2, 1)
    );
}
