//! Mapping from [`Palette`] onto egui's [`egui::Visuals`].
//!
//! One function per theme; everything the widget layer renders flows through
//! these two. Keeping it here means `theme/mod.rs` stays about fonts and
//! formatting, and the colour decisions are reviewable in one screen.

use eframe::egui::{
    self, Color32, CornerRadius, Stroke, Visuals,
};
use eframe::egui::style::{TableStyle, WidgetVisuals, Widgets};

use super::tokens::{Palette, radius};

pub fn apply(style: &mut egui::Style) {
    // `all_styles_mut` hands us each theme's style in turn; `dark_mode` tells
    // us which one we are looking at.
    style.visuals = if style.visuals.dark_mode {
        dark()
    } else {
        light()
    };
}

fn light() -> Visuals {
    build(&Palette::LIGHT, false)
}

fn dark() -> Visuals {
    build(&Palette::DARK, true)
}

fn build(p: &Palette, dark: bool) -> Visuals {
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    // Surfaces.
    v.panel_fill = p.bg_panel;
    v.window_fill = p.bg_elevated;
    v.extreme_bg_color = p.bg_sunken;
    v.faint_bg_color = p.bg_hover;
    v.text_edit_bg_color = Some(p.bg_sunken);

    // Text. `override_text_color` is what makes non-widget labels follow the
    // palette instead of egui's default grey.
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.text_muted);
    v.weak_text_alpha = 0.75;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.danger;

    // Frames and corners.
    v.window_corner_radius = CornerRadius::same(radius::WINDOW);
    v.menu_corner_radius = CornerRadius::same(radius::DIALOG);
    v.window_stroke = Stroke::new(1.0, p.line(dark));
    v.window_shadow = if dark {
        egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(115),
        }
    } else {
        egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(26),
        }
    };
    v.popup_shadow = v.window_shadow;
    v.window_highlight_topmost = false;
    v.resize_corner_size = 10.0;
    v.button_frame = false;
    v.collapsing_header_frame = false;

    // Selection: a tint behind the content plus an accent ring, instead of
    // egui's saturated blue that swallows the text.
    v.selection.bg_fill = p.bg_selected;
    // A calm tint only, so no ring is drawn. The colour still matters:
    // egui_extras paints selected table text with `selection.stroke.color`,
    // and a transparent one made the selected file name invisible.
    v.selection.stroke = Stroke::new(0.0, p.text);

    v.widgets = widgets(p, dark);
    v.table = table(p, dark);
    v.grid = egui::style::GridStyle {
        striped: false,
        ..Default::default()
    };

    v
}

fn widgets(p: &Palette, dark: bool) -> Widgets {
    let line = p.line(dark);
    // Separators and panel outlines need to be visible; the hairline is kept
    // for table rules, which sit on a white surface.
    let divider = Stroke::new(1.0, line);

    Widgets {
        // Static text and separators.
        noninteractive: WidgetVisuals {
            bg_fill: Color32::TRANSPARENT,
            weak_bg_fill: Color32::TRANSPARENT,
            bg_stroke: divider,
            corner_radius: CornerRadius::same(radius::CONTROL),
            fg_stroke: Stroke::new(1.0, p.text_faint),
            expansion: 0.0,
        },
        // Buttons at rest: no fill, no border. This is what removes the grey
        // block look the old build had.
        inactive: WidgetVisuals {
            bg_fill: Color32::TRANSPARENT,
            weak_bg_fill: Color32::TRANSPARENT,
            bg_stroke: Stroke::NONE,
            corner_radius: CornerRadius::same(radius::CONTROL),
            fg_stroke: Stroke::new(1.0, p.text),
            expansion: 0.0,
        },
        hovered: WidgetVisuals {
            bg_fill: p.bg_hover,
            weak_bg_fill: p.bg_hover,
            bg_stroke: Stroke::NONE,
            corner_radius: CornerRadius::same(radius::CONTROL),
            fg_stroke: Stroke::new(1.0, p.text),
            expansion: 0.0,
        },
        // Pressed / toggled on.
        active: WidgetVisuals {
            bg_fill: p.bg_selected,
            weak_bg_fill: p.bg_selected,
            bg_stroke: Stroke::new(1.0, p.accent),
            corner_radius: CornerRadius::same(radius::CONTROL),
            fg_stroke: Stroke::new(1.0, p.text),
            expansion: 0.0,
        },
        // Open combo box / menu owner.
        open: WidgetVisuals {
            bg_fill: p.bg_hover,
            weak_bg_fill: p.bg_hover,
            bg_stroke: Stroke::new(1.0, line),
            corner_radius: CornerRadius::same(radius::CONTROL),
            fg_stroke: Stroke::new(1.0, p.text),
            expansion: 0.0,
        },
    }
}

fn table(p: &Palette, dark: bool) -> TableStyle {
    TableStyle {
        striped: false,
        stripe_fill: None,
        header_fill: p.bg_panel,
        hovered_row_fill: Some(p.bg_hover),
        selected_row_fill: Some(p.bg_selected),
        outer_stroke: Stroke::NONE,
        corner_radius: CornerRadius::same(0),
        header_stroke: Stroke::new(1.0, p.line(dark)),
        // One hairline per row, and no alternating fill: the stripes made the
        // empty part of the name column the loudest thing on screen.
        row_stroke: Stroke::new(1.0, p.hairline(dark)),
        // No vertical rules: a file table reads better with rows only.
        column_stroke: Stroke::NONE,
        cell_margin: egui::Margin::symmetric(12, 0),
        resize_stroke: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_differ_in_fill() {
        let l = light();
        let d = dark();
        assert!(!l.dark_mode);
        assert!(d.dark_mode);
        assert_ne!(l.panel_fill, d.panel_fill);
        assert_ne!(l.override_text_color, d.override_text_color);
    }

    #[test]
    fn buttons_have_no_fill_at_rest() {
        for v in [light(), dark()] {
            assert_eq!(v.widgets.inactive.bg_fill, Color32::TRANSPARENT);
            assert_eq!(v.widgets.inactive.bg_stroke, Stroke::NONE);
            // Hover must be distinguishable from rest.
            assert_ne!(v.widgets.hovered.bg_fill, v.widgets.inactive.bg_fill);
        }
    }

    #[test]
    fn selection_is_a_tint_not_a_solid_accent() {
        for (v, p) in [(light(), Palette::LIGHT), (dark(), Palette::DARK)] {
            assert_eq!(v.selection.bg_fill, p.bg_selected);
            // No ring (width 0), but a real colour: egui_extras uses it as
            // the text colour of selected table cells.
            assert_eq!(v.selection.stroke.width, 0.0);
            assert_eq!(v.selection.stroke.color, p.text);
            // The tint must be tell apart from the hover fill.
            assert_ne!(v.selection.bg_fill, v.widgets.hovered.bg_fill);
        }
    }

    #[test]
    fn table_never_stripes() {
        for v in [light(), dark()] {
            assert!(!v.table.striped);
            assert_eq!(v.table.stripe_fill, None);
            assert!(v.table.hovered_row_fill.is_some());
            assert!(v.table.selected_row_fill.is_some());
        }
    }
}
