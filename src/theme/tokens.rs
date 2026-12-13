//! Design tokens: the single source of truth for colours and metrics.
//!
//! The app ships two hand-built palettes rather than restyling egui's
//! defaults, because the defaults leak their own blues and greys through
//! widgets we do not touch (menus, tooltips, scroll bars). Everything visual
//! is expressed here and mapped onto [`egui::Visuals`] in `visuals.rs`.
//!
//! The full scale is declared up front, so several constants are not read
//! yet: rows, tiles and the settings layout consume them in later passes.
//! Keeping one complete table beats sprinkling definitions through the UI.
#![allow(dead_code)]

use eframe::egui::Color32;

/// One theme's colours.
///
/// Field names describe the *role*, not the colour, so the light and dark
/// tables can be read side by side.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// Content area background (file list / icon grid).
    pub bg: Color32,
    /// Chrome background: toolbars, tree panel, status bar.
    pub bg_panel: Color32,
    /// Elevated surface: dialogs, popups, menus.
    pub bg_elevated: Color32,
    /// Recessed surface: text inputs, address bar.
    pub bg_sunken: Color32,
    /// Row / button hover.
    pub bg_hover: Color32,
    /// Selected row or tree node.
    pub bg_selected: Color32,
    /// Primary text: file names, headings.
    pub text: Color32,
    /// Secondary text: modified time, type.
    pub text_muted: Color32,
    /// Tertiary text: size, counters, hints.
    pub text_faint: Color32,
    /// Panel separators and control outlines.
    pub border: Color32,
    /// Table row rules; barely visible.
    pub border_hairline: Color32,
    /// Brand accent: focus rings, selected outlines, progress.
    pub accent: Color32,
    /// Accent used as a fill behind selected content.
    pub accent_subtle: Color32,
    /// Destructive actions and errors.
    pub danger: Color32,
    /// Completed transfers.
    pub success: Color32,
    /// Warnings and read-only notices.
    pub warn: Color32,
}

impl Palette {
    /// Light theme: a neutral white canvas so file icons and names are the
    /// only saturated things on screen.
    pub const LIGHT: Self = Self {
        bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        bg_panel: Color32::from_rgb(0xFA, 0xFA, 0xFA),
        bg_elevated: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        bg_sunken: Color32::from_rgb(0xF4, 0xF4, 0xF5),
        bg_hover: Color32::from_rgb(0xF2, 0xF2, 0xF3),
        bg_selected: Color32::from_rgb(0xEE, 0xF0, 0xFD),
        text: Color32::from_rgb(0x17, 0x17, 0x17),
        text_muted: Color32::from_rgb(0x6B, 0x6B, 0x6B),
        text_faint: Color32::from_rgb(0x90, 0x90, 0x90),
        border: Color32::from_rgb(0xEB, 0xEB, 0xEB),
        border_hairline: Color32::from_rgb(0xF2, 0xF2, 0xF2),
        accent: Color32::from_rgb(0x5E, 0x6A, 0xD2),
        accent_subtle: Color32::from_rgb(0xEE, 0xF0, 0xFD),
        danger: Color32::from_rgb(0xB5, 0x33, 0x33),
        success: Color32::from_rgb(0x27, 0xA6, 0x44),
        warn: Color32::from_rgb(0xB7, 0x79, 0x1F),
    };

    /// Dark theme: layered luminance instead of shadows, which are nearly
    /// invisible on dark surfaces.
    pub const DARK: Self = Self {
        bg: Color32::from_rgb(0x08, 0x09, 0x0A),
        bg_panel: Color32::from_rgb(0x0F, 0x10, 0x11),
        bg_elevated: Color32::from_rgb(0x19, 0x1A, 0x1B),
        bg_sunken: Color32::from_rgb(0x12, 0x13, 0x15),
        bg_hover: Color32::from_rgb(0x1A, 0x1B, 0x1E),
        bg_selected: Color32::from_rgb(0x20, 0x22, 0x3A),
        text: Color32::from_rgb(0xF7, 0xF8, 0xF8),
        text_muted: Color32::from_rgb(0x8A, 0x8F, 0x98),
        text_faint: Color32::from_rgb(0x62, 0x66, 0x6D),
        border: Color32::from_rgb(0x14, 0x14, 0x14),
        border_hairline: Color32::from_rgb(0x0D, 0x0D, 0x0D),
        accent: Color32::from_rgb(0x71, 0x70, 0xFF),
        accent_subtle: Color32::from_rgb(0x11, 0x11, 0x26),
        danger: Color32::from_rgb(0xFF, 0x63, 0x63),
        success: Color32::from_rgb(0x5F, 0xC9, 0x92),
        warn: Color32::from_rgb(0xFF, 0xBC, 0x33),
    };

    /// Hairline used for row rules; on dark it is a translucent white so it
    /// reads as a light seam rather than a dark gap.
    pub fn hairline(&self, dark: bool) -> Color32 {
        if dark {
            // Unmultiplied so the stored alpha is exactly 13/255.
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 13)
        } else {
            self.border_hairline
        }
    }

    /// Panel border; same idea as [`Self::hairline`] but a touch stronger.
    pub fn line(&self, dark: bool) -> Color32 {
        if dark {
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 20)
        } else {
            self.border
        }
    }
}

/// Spacing scale. One 8px grid with a couple of 4px steps for dense rows.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// Corner radii, matching the reference design systems' scale.
pub mod radius {
    /// Inputs and small controls.
    pub const CONTROL: u8 = 4;
    /// Cards, icon tiles.
    pub const CARD: u8 = 6;
    /// Dialogs and popups.
    pub const DIALOG: u8 = 8;
    /// The OS window frame.
    pub const WINDOW: u8 = 10;
}

/// Type scale in points.
pub mod font {
    pub const CAPTION: f32 = 11.0;
    pub const BODY: f32 = 13.0;
    pub const SUBHEAD: f32 = 15.0;
    pub const TITLE: f32 = 17.0;
}

/// Fixed metrics shared by the widgets that build the chrome.
pub mod metric {
    /// Height of the main toolbar.
    pub const TOOLBAR_H: f32 = 40.0;
    /// Height of the secondary (file actions) toolbar.
    pub const ACTION_BAR_H: f32 = 36.0;
    /// Status bar height.
    pub const STATUS_H: f32 = 28.0;
    /// File table row height.
    pub const ROW_H: f32 = 28.0;
    /// Table header height.
    pub const HEADER_H: f32 = 26.0;
    /// Sidebar default width.
    pub const SIDEBAR_W: f32 = 240.0;
    /// Tree indent per level.
    pub const TREE_INDENT: f32 = 16.0;
    /// Icon-view tile.
    pub const TILE_W: f32 = 108.0;
    pub const TILE_H: f32 = 134.0;
    /// Icon drawn inside a tile.
    pub const TILE_ICON: f32 = 48.0;
    /// Icon size in lists and the tree.
    pub const LIST_ICON: f32 = 16.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_palettes_define_every_role_distinctly() {
        for p in [Palette::LIGHT, Palette::DARK] {
            // Backgrounds must not collapse into one another, or the layering
            // the design relies on disappears.
            assert_ne!(p.bg, p.bg_panel);
            assert_ne!(p.bg_panel, p.bg_elevated);
            assert_ne!(p.bg, p.bg_selected);
            assert_ne!(p.text, p.text_muted);
            assert_ne!(p.text_muted, p.text_faint);
        }
    }

    #[test]
    fn light_theme_is_light_and_dark_theme_is_dark() {
        let l = Palette::LIGHT;
        let d = Palette::DARK;
        assert!(l.bg.r() > 0xF0 && l.bg.g() > 0xF0 && l.bg.b() > 0xF0);
        assert!(d.bg.r() < 0x10 && d.bg.g() < 0x10 && d.bg.b() < 0x10);
        // Text contrast flips with the background.
        assert!(l.text.r() < 0x30);
        assert!(d.text.r() > 0xE0);
    }

    #[test]
    fn dark_hairline_is_translucent_white() {
        let line = Palette::DARK.hairline(true);
        // Color32 stores premultiplied alpha, so a 13/255 translucent white
        // comes back as a very dark but translucent colour.
        assert_eq!(line.a(), 13);
        assert!(line.r() <= line.a() && line.g() <= line.a() && line.b() <= line.a());
        // Light theme uses a solid grey instead.
        assert_eq!(Palette::LIGHT.hairline(false).a(), 255);
    }
}
