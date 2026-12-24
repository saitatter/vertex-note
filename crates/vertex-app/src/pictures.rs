// SPDX-License-Identifier: AGPL-3.0-or-later
//! The colored icons of the C++ version. Their authors and licenses are in `copyright.txt`.

use gpui::SharedString;

macro_rules! pictures {
    ($($name:literal, $light:literal, $dark:literal;)*) => {
        &[$((
            $name,
            include_bytes!(concat!("../../../ui/iconsColor-", $light, "/actions/xopp-", $name, ".svg")),
            include_bytes!(concat!("../../../ui/iconsColor-", $dark, "/actions/xopp-", $name, ".svg")),
        ),)*]
    };
}

type Picture = (&'static str, &'static [u8], &'static [u8]);

/// Names, and the pictures for light and dark themes. Many are the same for both.
const PICTURES: &[Picture] = pictures![
    "audio-playback-pause", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "audio-playback-stop", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "audio-record", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "audio-seek-backwards", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "audio-seek-forwards", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "combo-layer", "light/hicolor/scalable", "dark/hicolor/scalable";
    "document-export-pdf", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "document-new", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "document-open", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "document-save", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "draw-arrow", "light/hicolor/scalable", "dark/hicolor/scalable";
    "draw-coordinate-system", "light/hicolor/scalable", "dark/hicolor/scalable";
    "draw-double-arrow", "light/hicolor/scalable", "dark/hicolor/scalable";
    "draw-ellipse", "light/hicolor/scalable", "dark/hicolor/scalable";
    "draw-line", "light/hicolor/scalable", "dark/hicolor/scalable";
    "draw-rect", "light/hicolor/scalable", "dark/hicolor/scalable";
    "draw-spline", "light/hicolor/scalable", "dark/hicolor/scalable";
    "edit-copy", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "edit-cut", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "edit-paste", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "edit-redo", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "edit-undo", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "fill", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "fullscreen", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "geometry-detach", "light/hicolor/scalable", "light/hicolor/scalable";
    "geometry-rotate", "light/hicolor/scalable", "light/hicolor/scalable";
    "geometry-scale", "light/hicolor/scalable", "light/hicolor/scalable";
    "geometry-translate", "light/hicolor/scalable", "light/hicolor/scalable";
    "geometry-weld", "light/hicolor/scalable", "light/hicolor/scalable";
    "go-to", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "hand", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "laser-pointer", "light/hicolor/scalable", "dark/hicolor/scalable";
    "line-style-dash-dot-with-pen", "light/hicolor/scalable", "dark/hicolor/scalable";
    "line-style-dash-with-pen", "light/hicolor/scalable", "dark/hicolor/scalable";
    "line-style-dot-with-pen", "light/hicolor/scalable", "dark/hicolor/scalable";
    "line-style-plain-with-pen", "light/hicolor/scalable", "dark/hicolor/scalable";
    "object-select", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "orientation-portrait", "light/hicolor/scalable", "dark/hicolor/scalable";
    "page-add", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "page-annotated-next", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "page-delete", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "page-spinner", "dark/hicolor/24x24", "dark/hicolor/24x24";
    "select-lasso", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "select-multilayer-rect", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "select-pdf-text-ht", "light/hicolor/scalable", "light/hicolor/scalable";
    "select-rect", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "shape-recognizer", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "show-paired-pages", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "sidebar-index", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "sidebar-layer", "light/hicolor/scalable", "dark/hicolor/scalable";
    "sidebar-layerstack", "light/hicolor/scalable", "dark/hicolor/scalable";
    "sidebar-page-preview", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "sidebar-show", "light/hicolor/scalable", "dark/hicolor/scalable";
    "snapping-grid", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "snapping-rotation", "light/hicolor/scalable", "dark/hicolor/scalable";
    "spacer", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "thickness-fine", "light/hicolor/scalable", "dark/hicolor/scalable";
    "thickness-medium", "light/hicolor/scalable", "dark/hicolor/scalable";
    "thickness-thick", "light/hicolor/scalable", "dark/hicolor/scalable";
    "tool-eraser", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "tool-highlighter", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "tool-image", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "tool-math-tex", "light/hicolor/scalable", "dark/hicolor/scalable";
    "tool-pencil", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "tool-text", "light/hicolor/scalable", "dark/hicolor/scalable";
    "toolbars-customize", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "toolbars-manage", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "transparent", "dark/hicolor/scalable", "dark/hicolor/scalable";
    "vertex-construction-circle", "light/hicolor/scalable", "light/hicolor/scalable";
    "vertex-construction-line", "light/hicolor/scalable", "light/hicolor/scalable";
    "vertex-edge", "light/hicolor/scalable", "light/hicolor/scalable";
    "vertex-object-select", "light/hicolor/scalable", "light/hicolor/scalable";
    "vertex-polyline", "light/hicolor/scalable", "light/hicolor/scalable";
    "vertex-select", "light/hicolor/scalable", "light/hicolor/scalable";
    "vertex-snap", "light/hicolor/scalable", "light/hicolor/scalable";
];

/// What shows which picture: commands, and parts of the toolbar. Those of the C++ version, as far as it has the same.
const USES: &[(&str, &str)] = &[
    ("file.new", "document-new"),
    ("file.open", "document-open"),
    ("file.save", "document-save"),
    ("file.save-as", "document-save"),
    ("file.export", "document-export-pdf"),
    ("edit.undo", "edit-undo"),
    ("edit.redo", "edit-redo"),
    ("edit.cut", "edit-cut"),
    ("edit.copy", "edit-copy"),
    ("edit.paste", "edit-paste"),
    ("edit.customize", "toolbars-customize"),
    ("edit.settings", "toolbars-manage"),
    ("insert.image", "tool-image"),
    ("insert.formula", "tool-math-tex"),
    ("page.add", "page-add"),
    ("page.duplicate", "page-add"),
    ("page.delete", "page-delete"),
    ("page.format", "orientation-portrait"),
    ("page.next-annotated", "page-annotated-next"),
    ("page.go-to", "go-to"),
    ("layer.add", "combo-layer"),
    ("layer.rename", "combo-layer"),
    ("view.layers", "sidebar-layerstack"),
    ("view.columns", "show-paired-pages"),
    ("view.sidebar", "sidebar-show"),
    ("view.full-screen", "fullscreen"),
    ("tool.hand", "hand"),
    ("tool.pen", "tool-pencil"),
    ("tool.highlighter", "tool-highlighter"),
    ("tool.eraser", "tool-eraser"),
    ("tool.laser", "laser-pointer"),
    ("tool.text", "tool-text"),
    ("tool.pdf-text", "select-pdf-text-ht"),
    ("tool.select-rectangle", "select-rect"),
    ("tool.select-lasso", "select-lasso"),
    ("tool.select-object", "object-select"),
    ("tool.vertical-space", "spacer"),
    ("tool.line", "draw-line"),
    ("tool.ellipse", "draw-ellipse"),
    ("tool.arrow", "draw-arrow"),
    ("tool.double-arrow", "draw-double-arrow"),
    ("tool.axes", "draw-coordinate-system"),
    ("tool.spline", "draw-spline"),
    ("tool.recognizer", "shape-recognizer"),
    ("tool.rectangle", "draw-rect"),
    ("tool.edge", "vertex-edge"),
    ("tool.polyline", "vertex-polyline"),
    ("tool.circle", "draw-ellipse"),
    ("tool.arc", "draw-ellipse"),
    ("tool.construction-line", "vertex-construction-line"),
    ("tool.construction-circle", "vertex-construction-circle"),
    ("tool.edit-geometry", "vertex-select"),
    ("snap.geometry", "vertex-snap"),
    ("snap.grid", "snapping-grid"),
    ("snap.angle", "snapping-rotation"),
    ("select.all-layers", "select-multilayer-rect"),
    ("eraser.cut", "tool-eraser"),
    ("eraser.whiteout", "transparent"),
    ("geometry.select-all", "vertex-object-select"),
    ("geometry.weld", "geometry-weld"),
    ("geometry.detach", "geometry-detach"),
    ("geometry.fill", "draw-rect"),
    ("geometry.divide", "draw-line"),
    ("geometry.transform", "geometry-scale"),
    ("geometry.extrude", "geometry-translate"),
    ("geometry.isometric", "geometry-rotate"),
    ("geometry.front", "vertex-object-select"),
    ("geometry.top", "geometry-scale"),
    ("constraint.coincident", "geometry-weld"),
    ("constraint.fixed-angle", "snapping-rotation"),
    ("constraint.radius", "draw-ellipse"),
    ("constraint.on-edge", "vertex-snap"),
    ("audio.record", "audio-record"),
    ("audio.play", "audio-playback-pause"),
    ("audio.stop", "audio-playback-stop"),
    ("audio.back", "audio-seek-backwards"),
    ("audio.forward", "audio-seek-forwards"),
    ("page.number", "page-spinner"),
    ("layer.current", "combo-layer"),
    ("sidebar.pages", "sidebar-page-preview"),
    ("sidebar.layers", "sidebar-layer"),
    ("sidebar.outline", "sidebar-index"),
    ("style.fill", "fill"),
    ("style.fine", "thickness-fine"),
    ("style.medium", "thickness-medium"),
    ("style.thick", "thickness-thick"),
    ("dashes.solid", "line-style-plain-with-pen"),
    ("dashes.dashed", "line-style-dash-with-pen"),
    ("dashes.dotted", "line-style-dot-with-pen"),
    ("dashes.mixed", "line-style-dash-dot-with-pen"),
];

const LIGHT: &str = "pictures/light/";
const DARK: &str = "pictures/dark/";

/// Where the picture of a command is among the assets.
pub fn picture(id: &str, dark: bool) -> Option<SharedString> {
    let (_, name) = USES.iter().find(|(used, _)| *used == id)?;
    let folder = if dark { DARK } else { LIGHT };
    Some(format!("{folder}{name}.svg").into())
}

pub fn load(path: &str) -> Option<&'static [u8]> {
    let find = |name: &str| {
        let name = name.strip_suffix(".svg")?;
        PICTURES.iter().find(|(own, ..)| *own == name)
    };
    if let Some(name) = path.strip_prefix(LIGHT) {
        find(name).map(|(_, light, _)| *light)
    } else {
        find(path.strip_prefix(DARK)?).map(|(.., dark)| *dark)
    }
}

#[cfg(test)]
mod tests {
    use super::{PICTURES, USES, load, picture};

    #[test]
    fn everything_has_its_picture() {
        for (id, _) in USES {
            for dark in [false, true] {
                let picture = picture(id, dark).unwrap();
                assert!(load(&picture).is_some(), "{id} needs {picture}");
            }
            let parts = [
                "page.number",
                "layer.current",
                "sidebar.pages",
                "sidebar.layers",
                "sidebar.outline",
            ];
            let is_part =
                parts.contains(id) || id.starts_with("style.") || id.starts_with("dashes.");
            assert!(is_part || crate::commands::find(id).is_some(), "{id}");
        }
        for (name, ..) in PICTURES {
            assert!(USES.iter().any(|(_, used)| used == name), "{name}");
        }
    }
}
