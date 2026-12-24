// SPDX-License-Identifier: AGPL-3.0-or-later
//! Icons from Lucide.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

gpui_kit_assets::icon_assets!(
    Extra,
    [
        ArrowDownToLine,
        ArrowLeft,
        ArrowLeftToLine,
        ArrowRight,
        ArrowRightToLine,
        ArrowUpRight,
        ArrowUpToLine,
        Axis3d,
        BetweenHorizontalStart,
        Bold,
        Box,
        BringToFront,
        ChartLine,
        Check,
        ChevronDown,
        ChevronFirst,
        ChevronLast,
        ChevronLeft,
        ChevronRight,
        ChevronUp,
        Circle,
        CircleDashed,
        CircleDot,
        ClipboardPaste,
        Copy,
        Eraser,
        Eye,
        EyeOff,
        FileDown,
        FilePlus,
        FileText,
        FolderOpen,
        Fullscreen,
        Grid3x3,
        Hand,
        Highlighter,
        Image,
        Italic,
        Lasso,
        Layers,
        LineSquiggle,
        Magnet,
        Menu,
        Mic,
        Minus,
        Moon,
        MousePointer2,
        MoveHorizontal,
        MoveUpRight,
        PanelLeft,
        Pause,
        Pen,
        Play,
        Plus,
        Puzzle,
        RectangleHorizontal,
        Redo2,
        Save,
        ScanText,
        Scissors,
        Search,
        SendToBack,
        Settings,
        Shapes,
        Sigma,
        Slash,
        Sparkles,
        Spline,
        Square,
        SquareDashedMousePointer,
        SquareMousePointer,
        Sun,
        TextCursor,
        Trash,
        Type,
        Undo2,
        Unlink,
        Waypoints,
        X,
        ZoomIn,
        ZoomOut
    ]
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if let Some(picture) = crate::pictures::load(path) {
            return Ok(Some(Cow::Borrowed(picture)));
        }
        match Extra.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => gpui_kit_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut paths = gpui_kit_assets::Assets.list(path)?;
        paths.extend(Extra.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit_assets::IconName;

    /// Icons that are not in the list above are just not shown.
    #[test]
    fn all_icons_are_included() {
        let sources = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap();
        let mut count = 0;
        for source in sources {
            let source = std::fs::read_to_string(source.unwrap().path()).unwrap();
            for prefix in ["IconName::", "Icon::"] {
                for (at, _) in source.match_indices(prefix) {
                    let rest = &source[at + prefix.len()..];
                    let end = rest.find(|c: char| !c.is_ascii_alphanumeric());
                    let name = &rest[..end.unwrap_or(rest.len())];
                    let icon = IconName::ALL
                        .iter()
                        .find(|icon| format!("{icon:?}") == name);
                    let Some(icon) = icon else {
                        continue;
                    };
                    let loaded = Assets.load(&icon.path()).unwrap();
                    assert!(loaded.is_some(), "{name} is missing");
                    count += 1;
                }
            }
        }
        assert!(count > 50);
    }
}
