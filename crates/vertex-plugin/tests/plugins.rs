// SPDX-License-Identifier: AGPL-3.0-or-later

use std::sync::Arc;
use std::time::{Duration, Instant};

use vertex_plugin::{Action, Context, Plugin, builtin};
use vertex_xopp::{Audio, Color, Element, Image, Layer, Page, Rect, Stroke, Text, Tool};

fn stroke(points: &[[f64; 2]]) -> Element {
    Element::Stroke(Stroke {
        color: Color::hex(0x3366cc),
        width: 2.0,
        points: points.to_vec(),
        audio: Some(Audio {
            file: "a.ogg".into(),
            timestamp_ms: 5,
        }),
        ..Stroke::default()
    })
}

fn context(elements: Vec<Element>) -> Context {
    let elements: Vec<_> = elements.into_iter().map(Arc::new).collect();
    Context {
        pages: vec![Page {
            layers: vec![Layer {
                elements: elements.clone(),
                ..Layer::default()
            }],
            ..Page::default()
        }],
        page: 0,
        selection: elements,
    }
}

/// The body of a command.
fn run(body: &str, context: Context) -> Result<Vec<Action>, String> {
    let script = format!("vertex.command({{ id = \"test\", run = function() {body} end }})");
    let plugin = Plugin::load("test", &script).map_err(|error| error.to_string())?;
    plugin
        .run("test", context)
        .map_err(|error| error.to_string())
}

fn message(body: &str) -> String {
    match &run(body, context(vec![])).unwrap()[..] {
        [Action::Message(text)] => text.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn elements_survive_a_script() {
    let mut text = Text {
        text: "ș & <".into(),
        font: "Serif Bold".into(),
        size: 14.0,
        x: 10.0,
        y: 20.0,
        color: Color::hex(0xff0000),
        audio: None,
    };
    let rect = Rect {
        left: 5.0,
        top: 5.0,
        right: 50.0,
        bottom: 60.0,
    };
    let image = Image {
        rect,
        data: vec![1, 2, 3],
    };
    let mut fancy = Stroke {
        tool: Tool::Highlighter,
        widths: vec![1.0, 2.0],
        points: vec![[0.0, 0.0], [10.0, 0.5], [20.0, 0.0]],
        fill: Some(128),
        dashes: vec![3.0, 1.0],
        ..Stroke::default()
    };
    let elements = vec![
        stroke(&[[1.0, 2.0], [3.5, 4.0]]),
        Element::Stroke(fancy.clone()),
        Element::Text(text.clone()),
        Element::Image(image.clone()),
    ];
    let actions = run(
        "vertex.replace(vertex.selection())",
        context(elements.clone()),
    )
    .unwrap();
    assert_eq!(actions, [Action::ReplaceSelection(elements.clone())]);

    let body = "local all = vertex.elements()
        for _, element in all do vertex.move(element, 5, 0) vertex.move(element, 5, 1) end
        all[1].color = '#00ff00'
        vertex.replace(all)";
    let actions = run(body, context(elements)).unwrap();
    let [Action::ReplaceSelection(moved)] = &actions[..] else {
        panic!("{actions:?}");
    };
    let Element::Stroke(first) = &moved[0] else {
        panic!("{moved:?}");
    };
    assert_eq!(first.points, [[11.0, 3.0], [13.5, 5.0]]);
    assert_eq!(first.color, Color::hex(0x00ff00));
    assert!(first.audio.is_some());
    fancy.points = vec![[10.0, 1.0], [20.0, 1.5], [30.0, 1.0]];
    assert_eq!(moved[1], Element::Stroke(fancy));
    (text.x, text.y) = (20.0, 21.0);
    assert_eq!(moved[2], Element::Text(text));
    let Element::Image(moved) = &moved[3] else {
        panic!("{moved:?}");
    };
    assert_eq!(
        (moved.rect.left, moved.rect.top, moved.data.len()),
        (15.0, 6.0, 3)
    );
}

#[test]
fn scripts_create_things() {
    let body = "
        vertex.add({
            { kind = 'stroke', points = { { 0, 0 }, { 10, 10 } }, dashes = {} },
            { kind = 'text', text = 'Hello', x = 5, y = 6 },
            { kind = 'geometry', vertices = { { 0, 0 }, { 9, 0 }, { 0, 9 } }, edges = { { 1, 2 }, { 2, 3 }, { 3, 1 } } },
        })
        vertex.add_page({ width = 300, style = 'graph', color = '#eeeeee' })
        vertex.run('view.fit-page')";
    let actions = run(body, context(vec![])).unwrap();
    let [Action::Add(added), Action::AddPage(page), Action::Run(id)] = &actions[..] else {
        panic!("{actions:?}");
    };
    assert_eq!(added.len(), 3);
    let Element::Geometry(geometry) = &added[2] else {
        panic!("{added:?}");
    };
    assert_eq!(
        (
            geometry.object.vertices().len(),
            geometry.object.edges().len()
        ),
        (3, 3)
    );
    assert_eq!((page.width, page.height), (300.0, Page::default().height));
    assert_eq!(id, "view.fit-page");
    assert_eq!(
        message("local p = vertex.page() print(p.index .. '/' .. p.count .. p.style)"),
        "1/1plain"
    );
}

#[test]
fn wrong_values_are_refused() {
    for elements in [
        "{ { kind = 'stroke' } }",
        "{ { kind = 'stroke', points = { { 0 / 0, 1 } } } }",
        "{ { kind = 'stroke', points = { { 0, 1e300 } } } }",
        "{ { kind = 'stroke', points = { { 0, 1 } }, width = -1 } }",
        "{ { kind = 'stroke', points = { { 0, 1 } }, color = 'red' } }",
        "{ { kind = 'stroke', points = { { 0, 1 } }, colour = '#ff0000' } }",
        "{ { kind = 'stroke', points = { { 0, 1 }, { 1, 1 } }, widths = { 1, 2 } } }",
        "{ { kind = 'image' } }",
        "{ { kind = 'image', source = 7 } }",
        "{ { kind = 'geometry', vertices = { { 0, 0 } }, edges = { { 1, 2 } } } }",
        "{ { kind = 'other' } }",
    ] {
        let result = run(&format!("vertex.add({elements})"), context(vec![]));
        assert!(result.is_err(), "{elements}: {result:?}");
    }
    // Nothing of a script that fails is done.
    assert!(run("vertex.delete() error('no')", context(vec![])).is_err());
}

#[test]
fn scripts_cannot_leave_the_sandbox() {
    let names =
        "for _, name in { 'io', 'os', 'require', 'loadstring', 'package', 'debug', 'dofile' } do
        if getfenv()[name] ~= nil then error(name) end
    end vertex.message('fine')";
    assert_eq!(message(names), "fine");
    assert!(run("vertex.command = nil", context(vec![])).is_err());
    assert!(run("string.rep = nil", context(vec![])).is_err());
    assert!(
        run(
            "vertex.command({ id = 'late', run = print })",
            context(vec![])
        )
        .is_err()
    );
}

#[test]
fn endless_scripts_are_stopped() {
    let start = Instant::now();
    let endless = "while true do pcall(function() while true do end end) end";
    assert!(
        run(endless, context(vec![]))
            .unwrap_err()
            .contains("too long")
    );
    assert!(start.elapsed() < Duration::from_secs(8));
}

#[test]
fn memory_is_limited() {
    let greedy = "local t = {} while true do table.insert(t, string.rep('x', 1000000)) end";
    assert!(run(greedy, context(vec![])).is_err());
}

fn installed(id: &str) -> Plugin {
    let found = builtin().into_iter().find(|found| found.id == id).unwrap();
    Plugin::load(id, &found.script().unwrap()).unwrap()
}

#[test]
fn aligning() {
    let plugin = installed("align");
    assert_eq!(plugin.commands().len(), 8);
    let line = |x: f64, y: f64| stroke(&[[x, y], [x + 10.0, y]]);
    let elements = vec![line(0.0, 0.0), line(50.0, 10.0), line(100.0, 50.0)];
    let places = |id: &str| {
        let actions = plugin.run(id, context(elements.clone())).unwrap();
        let [Action::ReplaceSelection(moved)] = &actions[..] else {
            panic!("{actions:?}");
        };
        let start = |element: &Element| match element {
            Element::Stroke(stroke) => stroke.points[0].map(f64::round),
            _ => panic!(),
        };
        moved.iter().map(start).collect::<Vec<_>>()
    };
    assert_eq!(places("left"), [[0.0, 0.0], [0.0, 10.0], [0.0, 50.0]]);
    assert_eq!(places("bottom"), [[0.0, 50.0], [50.0, 50.0], [100.0, 50.0]]);
    assert_eq!(
        places("distribute-y"),
        [[0.0, 0.0], [50.0, 25.0], [100.0, 50.0]]
    );
    let actions = plugin.run("left", context(vec![])).unwrap();
    assert!(matches!(&actions[..], [Action::Message(_)]));
}

#[test]
fn questions_are_answered_later() {
    let plugin = installed("polygon");
    let actions = plugin.run("add", context(vec![])).unwrap();
    let [Action::Ask { fields, .. }] = &actions[..] else {
        panic!("{actions:?}");
    };
    assert_eq!(
        (fields[0].id.as_str(), fields[0].value.as_str()),
        ("sides", "6")
    );
    let answer = |sides: &str| {
        plugin.run("add", context(vec![])).unwrap();
        let values = [("sides", sides), ("radius", "50")];
        let values = values.map(|(id, value)| (id.to_owned(), value.to_owned()));
        plugin.answer(&values, context(vec![])).unwrap()
    };
    let actions = answer("5");
    let [Action::Add(added)] = &actions[..] else {
        panic!("{actions:?}");
    };
    assert!(matches!(&added[0], Element::Geometry(g) if g.object.edges().len() == 5));
    assert!(matches!(&answer("two")[..], [Action::Message(_)]));
    // There is nothing to answer anymore.
    assert!(plugin.answer(&[], context(vec![])).unwrap().is_empty());
}
