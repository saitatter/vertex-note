// SPDX-License-Identifier: AGPL-3.0-or-later
//! The tools, and what can be adjusted about them.

use serde::{Deserialize, Serialize};
use vertex_xopp::Color;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tool {
    Hand,
    #[default]
    Pen,
    Highlighter,
    Eraser,
    /// Ink that vanishes.
    Laser,
    Text,
    PdfText,
    SelectRectangle,
    SelectLasso,
    SelectObject,
    VerticalSpace,
    // Drawn as strokes.
    Line,
    Ellipse,
    Arrow,
    DoubleArrow,
    Axes,
    Spline,
    /// Replaces drawn shapes by exact ones.
    Recognizer,
    // Precise geometry.
    Rectangle,
    Edge,
    Polyline,
    Circle,
    Arc,
    ConstructionLine,
    ConstructionCircle,
    EditGeometry,
}

impl Tool {
    pub fn selects(self) -> bool {
        matches!(
            self,
            Self::SelectRectangle | Self::SelectLasso | Self::SelectObject
        )
    }

    /// How many points the tools need that are used by clicking; `None` for all others.
    pub(crate) fn points(self) -> Option<usize> {
        Some(match self {
            Self::Line
            | Self::Ellipse
            | Self::Arrow
            | Self::DoubleArrow
            | Self::Axes
            | Self::Rectangle
            | Self::Edge
            | Self::Circle
            | Self::ConstructionLine
            | Self::ConstructionCircle => 2,
            Self::Arc => 3,
            Self::Spline | Self::Polyline => usize::MAX,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EraserMode {
    /// Cuts strokes where it goes.
    #[default]
    Cut,
    /// Removes whatever it touches.
    Delete,
    /// Covers everything with white.
    Whiteout,
}

/// What the shape recognizer looks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Recognize {
    /// Large shapes, and text from everything else.
    #[default]
    Everything,
    Shapes,
    Text,
}

mod hex {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    use vertex_xopp::Color;

    pub fn serialize<S: Serializer>(color: &Color, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!(
            "#{:02x}{:02x}{:02x}",
            color.r, color.g, color.b
        ))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Color, D::Error> {
        let text = String::deserialize(deserializer)?;
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6);
        let value = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
        value
            .map(Color::hex)
            .ok_or_else(|| D::Error::custom("expected a color such as #3333cc"))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    #[serde(with = "hex")]
    pub color: Color,
    pub width: f64,
    /// Opacity of the inside of closed shapes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<u8>,
    /// Lengths of dashes and gaps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dashes: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub pen: Style,
    pub highlighter: Style,
    pub laser: Style,
    pub eraser: EraserMode,
    pub eraser_radius: f64,
    pub font: String,
    pub font_size: f64,
    #[serde(with = "hex")]
    pub text_color: Color,
    pub pressure: bool,
    /// Removes the steps from what was written with whole pixels.
    pub smooth: bool,
    pub recognize: Recognize,
    pub snap_geometry: bool,
    pub snap_grid: bool,
    pub grid: f64,
    /// Lines that are almost horizontal, vertical, or diagonal become so.
    pub snap_angle: bool,
    /// Select from all visible layers instead of the current one.
    pub all_layers: bool,
}

impl Default for Options {
    fn default() -> Self {
        let style = |color, width| Style {
            color: Color::hex(color),
            width,
            fill: None,
            dashes: vec![],
        };
        Self {
            pen: style(0x000000, 1.41),
            highlighter: style(0xffff00, 8.5),
            laser: style(0xff0000, 2.26),
            eraser: EraserMode::Cut,
            eraser_radius: 4.25,
            font: "Sans".into(),
            font_size: 12.0,
            text_color: Color::BLACK,
            pressure: true,
            smooth: true,
            recognize: Recognize::default(),
            snap_geometry: true,
            snap_grid: false,
            grid: 14.173_228,
            snap_angle: true,
            all_layers: false,
        }
    }
}

impl Options {
    /// The style that a tool draws with.
    pub fn style(&self, tool: Tool) -> &Style {
        match tool {
            Tool::Highlighter => &self.highlighter,
            Tool::Laser => &self.laser,
            _ => &self.pen,
        }
    }

    pub fn style_mut(&mut self, tool: Tool) -> &mut Style {
        match tool {
            Tool::Highlighter => &mut self.highlighter,
            Tool::Laser => &mut self.laser,
            _ => &mut self.pen,
        }
    }
}
