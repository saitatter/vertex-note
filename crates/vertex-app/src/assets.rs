// SPDX-License-Identifier: AGPL-3.0-or-later
//! Icons from Lucide.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

gpui_kit_assets::icon_assets!(
    Extra,
    [
        ArrowDownToLine,
        ArrowUpRight,
        ArrowUpToLine,
        Axis3d,
        BetweenHorizontalStart,
        Box,
        BringToFront,
        ChartLine,
        ChevronDown,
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
        Grid3x3,
        Hand,
        Highlighter,
        Image,
        Layers,
        Lasso,
        LineSquiggle,
        Magnet,
        Menu,
        Mic,
        MousePointer2,
        MoveHorizontal,
        MoveUpRight,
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
        TextCursor,
        Trash,
        Type,
        Undo2,
        Unlink,
        Waypoints,
        ZoomIn,
        ZoomOut
    ]
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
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
