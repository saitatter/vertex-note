// SPDX-License-Identifier: AGPL-3.0-or-later
//! Colors of the light and the dark theme, and what all buttons have in common.

use gpui::*;
use gpui_component::button::Button;
use gpui_component::{Placement, Theme, ThemeMode};

use crate::settings;

struct Colors {
    /// Menus, toolbars, and the bars below the pages.
    bar: u32,
    /// Dialogs.
    window: u32,
    sidebar: u32,
    /// Behind the pages.
    desk: u32,
    /// Menus that are open, and hints.
    popover: u32,
    border: u32,
    /// Below the pointer.
    hover: u32,
    button: u32,
    button_hover: u32,
    button_active: u32,
}

const LIGHT: Colors = Colors {
    bar: 0xf6f5f4,
    window: 0xfafaf9,
    sidebar: 0xffffff,
    desk: 0xdcdad5,
    popover: 0xffffff,
    border: 0xcdc7c2,
    hover: 0xdedad6,
    button: 0xebe8e6,
    button_hover: 0xdedad6,
    button_active: 0xcfcac5,
};

const DARK: Colors = Colors {
    bar: 0x303030,
    window: 0x2b2b2b,
    sidebar: 0x292929,
    desk: 0x1e1e1e,
    popover: 0x383838,
    border: 0x4a4a4a,
    // Buttons without a border only use half of it.
    hover: 0x666666,
    button: 0x404040,
    button_hover: 0x4e4e4e,
    button_active: 0x5a5a5a,
};

pub fn apply_theme(theme: settings::Theme, window: &mut Window, cx: &mut App) {
    match theme {
        settings::Theme::System => Theme::sync_system_appearance(Some(window), cx),
        settings::Theme::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        settings::Theme::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
    }
    Theme::update(cx, |theme| {
        let new = if theme.mode.is_dark() { DARK } else { LIGHT };
        let color = |code| Hsla::from(rgb(code));
        let colors = &mut theme.colors;
        colors.title_bar = color(new.bar);
        colors.background = color(new.window);
        colors.sidebar = color(new.sidebar);
        colors.muted = color(new.desk);
        colors.popover = color(new.popover);
        colors.border = color(new.border);
        colors.input = color(new.border);
        colors.accent = color(new.hover);
        colors.list_hover = color(new.hover);
        colors.button = color(new.button);
        colors.button_hover = color(new.button_hover);
        colors.button_active = color(new.button_active);
        colors.secondary = color(new.button);
        colors.secondary_hover = color(new.button_hover);
        colors.secondary_active = color(new.button_active);
    });
}

/// All buttons show that they can be clicked, and their hint does not cover the ones above.
pub fn new_button(id: impl Into<ElementId>) -> Button {
    Button::new(id)
        .cursor_pointer()
        .tooltip_placement(Placement::Bottom)
}
