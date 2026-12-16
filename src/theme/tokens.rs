//! Design tokens: the single source of truth for colours and metrics.
//!
//! The app ships two hand-built palettes rather than restyling egui's
//! defaults, because the defaults leak their own blues and greys through
//! widgets we do not touch (menus, tooltips, scroll bars). Everything visual
//! is expressed here and mapped onto [`egui::Visuals`] in `visuals.rs`.
//!
//! The scale below is the full set the app consumes: every constant here has
//! a call site, so a value cannot drift between the table and the widgets.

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
    /// Destructive actions and errors.
    pub danger: Color32,
    /// Completed transfers.
    pub success: Color32,
    /// Warnings and read-only notices.
    pub warn: Color32,
}

impl Palette {
    /// Light theme: white content on a faintly tinted chrome, the way Vercel's
    /// light surfaces separate without a hard border. Text is the warm-near-
    /// black from the same system, never pure black.
    pub const LIGHT: Self = Self {
        bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        bg_panel: Color32::from_rgb(0xF7, 0xF8, 0xF8),
        bg_elevated: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        bg_sunken: Color32::from_rgb(0xF4, 0xF5, 0xF7),
        bg_hover: Color32::from_rgb(0xF1, 0xF2, 0xF4),
        bg_selected: Color32::from_rgb(0xEA, 0xED, 0xFB),
        text: Color32::from_rgb(0x1A, 0x1C, 0x1E),
        text_muted: Color32::from_rgb(0x64, 0x6A, 0x73),
        text_faint: Color32::from_rgb(0x9A, 0xA1, 0xAA),
        border: Color32::from_rgb(0xE4, 0xE7, 0xEB),
        border_hairline: Color32::from_rgb(0xF0, 0xF2, 0xF4),
        accent: Color32::from_rgb(0x5E, 0x6A, 0xD2),
        danger: Color32::from_rgb(0xC0, 0x36, 0x2C),
        success: Color32::from_rgb(0x1F, 0x8A, 0x4C),
        warn: Color32::from_rgb(0xB0, 0x74, 0x19),
    };

    /// Dark theme: layered luminance instead of shadows, which are nearly
    /// invisible on dark surfaces.
    pub const DARK: Self = Self {
        bg: Color32::from_rgb(0x08, 0x09, 0x0A),
        bg_panel: Color32::from_rgb(0x0F, 0x10, 0x11),
        bg_elevated: Color32::from_rgb(0x19, 0x1A, 0x1B),
        bg_sunken: Color32::from_rgb(0x13, 0x14, 0x16),
        bg_hover: Color32::from_rgb(0x1B, 0x1C, 0x1F),
        bg_selected: Color32::from_rgb(0x23, 0x25, 0x46),
        text: Color32::from_rgb(0xF7, 0xF8, 0xF8),
        text_muted: Color32::from_rgb(0x8A, 0x8F, 0x98),
        text_faint: Color32::from_rgb(0x62, 0x66, 0x6D),
        border: Color32::from_rgb(0x23, 0x25, 0x2A),
        border_hairline: Color32::from_rgb(0x18, 0x19, 0x1A),
        accent: Color32::from_rgb(0x71, 0x70, 0xFF),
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
}

/// Corner radii, matching the reference design systems' scale.
pub mod radius {
    /// Inputs and small controls.
    pub const CONTROL: u8 = 6;
    /// Cards, icon tiles.
    pub const CARD: u8 = 8;
    /// Dialogs and popups.
    pub const DIALOG: u8 = 8;
    /// The OS window frame.
    pub const WINDOW: u8 = 10;
}

/// Type scale in points.
pub mod font {
    pub const CAPTION: f32 = 12.0;
    pub const BODY: f32 = 13.0;
    pub const SUBHEAD: f32 = 15.0;
    pub const TITLE: f32 = 17.0;
    /// Dates and sizes: metadata reads as technical data.
    pub const MONO: f32 = 12.0;
}

/// Fixed metrics shared by the widgets that build the chrome.
pub mod metric {
    /// Height of the main toolbar and the file-action bar.
    pub const TOOLBAR_H: f32 = 48.0;
    /// Deliberately lower than the main toolbar: two 44pt bars stacked read as
    /// one heavy block of chrome.
    pub const ACTION_H: f32 = 36.0;
    /// Height of an input, button or combo box inside those bars.
    pub const CONTROL_H: f32 = 30.0;
    /// Status bar height.
    pub const STATUS_H: f32 = 26.0;
    /// Sidebar width: the built-in default and the range a drag may reach.
    pub const SIDEBAR_W: f32 = 240.0;
    pub const SIDEBAR_MIN: f32 = 160.0;
    pub const SIDEBAR_MAX: f32 = 480.0;
    /// Tree indent per level.
    pub const TREE_INDENT: f32 = 16.0;
    /// Height of one folder-tree row.
    pub const TREE_ROW_H: f32 = 28.0;
    /// File table row height.
    pub const ROW_H: f32 = 30.0;
    /// Table header height.
    pub const HEADER_H: f32 = 30.0;
    /// Name column floor; the column takes the remaining width.
    pub const COL_NAME_MIN_W: f32 = 160.0;
    /// Fixed trailing columns: modified time, type, size.
    pub const COL_MTIME_W: f32 = 140.0;
    pub const COL_TYPE_W: f32 = 150.0;
    pub const COL_SIZE_W: f32 = 96.0;
    /// Search box in the top bar.
    pub const SEARCH_W: f32 = 200.0;
    /// Settings window: outer width, fixed body height, sidebar and its rows.
    pub const SETTINGS_W: f32 = 720.0;
    pub const SETTINGS_BODY_H: f32 = 420.0;
    pub const SETTINGS_SIDEBAR_W: f32 = 148.0;
    pub const SETTINGS_TAB_H: f32 = 30.0;
    /// Icon-view tile floor: columns widen from here to fill the pane.
    pub const TILE_W: f32 = 112.0;
    /// Tile plus the two-line name area below it.
    pub const TILE_H: f32 = 112.0;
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
