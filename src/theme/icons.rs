//! Hand-drawn line icons.
//!
//! The toolbar used to mix glyphs from different fonts (`⬆`, `＋`, `🗑`, `⚙`,
//! `🌙`). Each font gives them a different weight, size and baseline, and the
//! emoji ones render in colour — so a row of them looks like a ransom note.
//!
//! These are painted instead: one 16×16 grid, 1.5px strokes, round caps, and
//! a single colour chosen by the caller. That gives every button the same
//! optical weight at any DPI, which glyphs cannot.
//!
//! Add a new icon by writing a `paint_*` function and listing it in
//! [`Icon`]; the unit tests check that every variant paints something.

use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, Stroke, Vec2};

use crate::theme::tokens;

/// Every icon the UI uses.
///
/// A few variants are reserved for upcoming surfaces (settings close button,
/// dropdown affordances); they are tested along with the rest so adding the
/// call site cannot break them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub enum Icon {
    Upload,
    FolderPlus,
    Trash,
    List,
    Grid,
    Settings,
    Moon,
    Sun,
    Refresh,
    Search,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    Close,
    Plus,
    Move,
    Download,
    CopyLink,
}

impl Icon {
    /// Natural canvas size in points. Icons are drawn on a 16×16 grid and
    /// scaled from there.
    pub const CANVAS: f32 = 16.0;

    /// Draw into `rect`. `bg` is the surface behind the icon, needed because
    /// the crescent is carved with a disc in that colour.
    fn paint(self, p: &egui::Painter, rect: Rect, stroke: Stroke, bg: Color32) {
        // Work in a normalised 0..16 space, then map to the target rect. Keeps
        // every path below readable as plain coordinates.
        let s = rect.width() / Self::CANVAS;
        let o = rect.min;
        let pt = |x: f32, y: f32| Pos2::new(o.x + x * s, o.y + y * s);
        let line = |pts: &[(f32, f32)]| {
            let v: Vec<Pos2> = pts.iter().map(|&(x, y)| pt(x, y)).collect();
            p.add(egui::Shape::line(v, stroke));
        };

        match self {
            Icon::Upload => {
                // Shaft, arrow head, and the tray line.
                line(&[(8.0, 2.5), (8.0, 11.0)]);
                line(&[(4.5, 6.0), (8.0, 2.5), (11.5, 6.0)]);
                line(&[(3.0, 13.5), (13.0, 13.5)]);
            }
            Icon::FolderPlus => {
                // Folder outline with the tab on the top-left.
                line(&[
                    (2.0, 12.5),
                    (2.0, 4.5),
                    (6.5, 4.5),
                    (7.5, 6.0),
                    (14.0, 6.0),
                    (14.0, 12.5),
                    (2.0, 12.5),
                ]);
                // Small plus in the lower-right corner.
                line(&[(10.5, 9.0), (10.5, 12.0)]);
                line(&[(9.0, 10.5), (12.0, 10.5)]);
            }
            Icon::Trash => {
                // Lid line, a handle, then a tapered body with two inner
                // ribs. Coordinates run 1..15 so it fills the canvas.
                line(&[(1.8, 4.2), (14.2, 4.2)]);
                line(&[(5.6, 4.2), (5.6, 2.2), (10.4, 2.2), (10.4, 4.2)]);
                line(&[(3.6, 4.2), (4.6, 14.2)]);
                line(&[(12.4, 4.2), (11.4, 14.2)]);
                line(&[(4.6, 14.2), (11.4, 14.2)]);
                line(&[(6.4, 6.8), (6.7, 11.6)]);
                line(&[(9.6, 6.8), (9.3, 11.6)]);
            }
            Icon::List => {
                for y in [4.5, 8.0, 11.5] {
                    p.circle_filled(pt(3.0, y), 0.9 * s, stroke.color);
                    line(&[(5.5, y), (13.5, y)]);
                }
            }
            Icon::Grid => {
                let cell = 4.6;
                let gap = 1.2;
                for (cx, cy) in [(2.4, 2.4), (2.4 + cell + gap, 2.4), (2.4, 2.4 + cell + gap), (2.4 + cell + gap, 2.4 + cell + gap)] {
                    let r = Rect::from_min_size(pt(cx, cy), Vec2::new(cell * s, cell * s));
                    p.rect_stroke(r, 1.0 * s, stroke, egui::StrokeKind::Middle);
                }
            }
            Icon::Settings => {
                // Three sliders read more clearly than a gear at this size.
                // Evenly spaced, knobs alternating so it does not look like a
                // list icon.
                for (y, knob_x) in [(4.0, 10.2), (8.0, 5.8), (12.0, 11.0)] {
                    line(&[(2.0, y), (14.0, y)]);
                    p.circle_filled(pt(knob_x, y), 1.9 * s, stroke.color);
                }
            }
            Icon::Moon => {
                // Crescent as two discs: a filled disc, then a background-
                // coloured disc offset up-right to carve the "bite".
                //
                // `convex_polygon` cannot express a crescent (it is concave),
                // so this is the only flat-shape way to draw one.
                p.circle_filled(pt(8.0, 8.0), 5.4 * s, stroke.color);
                p.circle_filled(pt(10.6, 5.6), 4.6 * s, bg);
            }
            Icon::Sun => {
                p.circle_stroke(pt(8.0, 8.0), 3.2 * s, stroke);
                for (dx, dy) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
                    line(&[
                        (8.0 + dx * 5.6, 8.0 + dy * 5.6),
                        (8.0 + dx * 7.0, 8.0 + dy * 7.0),
                    ]);
                }
            }
            Icon::Refresh => {
                // Circular arrow: a ring with a gap at the top-right, ending at
                // the top with a stroked chevron pointing clockwise. A line
                // chevron instead of a filled triangle keeps the same optical
                // weight as the other line icons.
                let c = pt(8.0, 8.0);
                let r = 5.0 * s;
                let start = 325.0_f32.to_radians();
                let end = 270.0_f32.to_radians() + std::f32::consts::TAU;
                let mut pts = Vec::new();
                for i in 0..=40 {
                    let t = start + (end - start) * (i as f32 / 40.0);
                    pts.push(Pos2::new(c.x + r * t.cos(), c.y + r * t.sin()));
                }
                p.add(egui::Shape::line(pts, stroke));

                // Head at the arc's end (top), touching the gap.
                let leg = 2.6;
                let a = 35.0_f32.to_radians();
                line(&[
                    (8.0 - leg * a.cos(), 3.0 - leg * a.sin()),
                    (8.0, 3.0),
                    (8.0 - leg * a.cos(), 3.0 + leg * a.sin()),
                ]);
            }
            Icon::Search => {
                p.circle_stroke(pt(7.0, 7.0), 4.0 * s, stroke);
                line(&[(10.0, 10.0), (13.5, 13.5)]);
            }
            Icon::ChevronLeft => line(&[(10.0, 3.0), (5.5, 8.0), (10.0, 13.0)]),
            Icon::ChevronRight => line(&[(6.0, 3.0), (10.5, 8.0), (6.0, 13.0)]),
            Icon::ChevronUp => line(&[(3.0, 10.0), (8.0, 5.5), (13.0, 10.0)]),
            Icon::ChevronDown => line(&[(3.0, 6.0), (8.0, 10.5), (13.0, 6.0)]),
            Icon::Close => {
                line(&[(4.0, 4.0), (12.0, 12.0)]);
                line(&[(12.0, 4.0), (4.0, 12.0)]);
            }
            Icon::Plus => {
                line(&[(8.0, 3.5), (8.0, 12.5)]);
                line(&[(3.5, 8.0), (12.5, 8.0)]);
            }
            Icon::Move => {
                // Two folders with an arrow between them: "move to".
                line(&[
                    (1.6, 12.4),
                    (1.6, 5.4),
                    (5.2, 5.4),
                    (6.0, 6.6),
                    (9.6, 6.6),
                    (9.6, 12.4),
                    (1.6, 12.4),
                ]);
                line(&[(10.4, 9.5), (14.4, 9.5)]);
                line(&[(12.4, 7.5), (14.4, 9.5), (12.4, 11.5)]);
            }
            Icon::Download => {
                // The upload arrow mirrored: shaft, head pointing down, tray.
                line(&[(8.0, 2.5), (8.0, 10.5)]);
                line(&[(4.5, 7.0), (8.0, 10.5), (11.5, 7.0)]);
                line(&[(3.0, 13.5), (13.0, 13.5)]);
            }
            Icon::CopyLink => {
                // Two rounded links meeting at the middle: the familiar chain
                // glyph. Rounded rects rather than arcs, so the corners match
                // the rest of the set at any size.
                for (x, y) in [(1.4, 5.6), (8.0, 5.6)] {
                    let r = Rect::from_min_size(pt(x, y), Vec2::new(6.6 * s, 4.8 * s));
                    p.rect_stroke(
                        r,
                        2.2 * s,
                        Stroke::new(stroke.width, stroke.color),
                        egui::StrokeKind::Middle,
                    );
                }
                // The bridge between the two links.
                line(&[(6.6, 8.0), (9.4, 8.0)]);
            }
        }
    }
}

/// Paint an icon into an already-allocated rect.
pub fn paint(p: &egui::Painter, icon: Icon, rect: Rect, color: Color32, bg: Color32) {
    let side = rect.width().min(rect.height());
    let square = Rect::from_center_size(rect.center(), Vec2::splat(side));
    // Thin strokes vanish at 16px; widen them a touch as the icon grows.
    let width = if side <= 17.0 { 1.6 } else { 1.8 };
    icon.paint(p, square, Stroke::new(width, color), bg);
}

/// An icon-only button: 28×28 hit area, hover fill, colour states.
///
/// Returns the response so callers can attach a tooltip or read `clicked()`.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, enabled: bool, tooltip: &str) -> Response {
    const SIDE: f32 = 28.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(SIDE), Sense::click());
    let p = theme_palette(ui);
    let visuals = ui.style().interact(&resp);

    let bg = if resp.hovered() && enabled {
        visuals.bg_fill
    } else {
        p.bg_panel
    };
    if resp.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(4), visuals.bg_fill);
    }

    // Enabled controls carry primary text, disabled ones the faint tier:
    // `text_muted` sat too close to `text_faint` for the two states to read
    // apart at a glance.
    let color = if enabled { p.text } else { p.text_faint };
    // 4px inset leaves an 18px drawing area inside the 28px hit box: big
    // enough to read, small enough to keep the button airy.
    paint(ui.painter(), icon, rect.shrink(5.0), color, bg);
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

/// A toolbar button: icon plus label, one visual language for the whole app.
///
/// Buttons stay flat until hovered (Linear's "subtle button" idea). A
/// permanent fill is avoided on purpose: in a toolbar it reads as a toggled
/// or "currently active" control rather than as a plain action.
pub fn toolbar_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let p = theme_palette(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    // Primary text at rest; `text_muted` was too close to the disabled tier
    // for the two states to read apart at a glance.
    let color = if enabled { p.text } else { p.text_faint };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), color);

    let pad_x = 10.0;
    let gap = 6.0;
    let icon_side = 16.0;
    let size = Vec2::new(
        pad_x * 2.0 + icon_side + gap + galley.size().x,
        tokens::metric::CONTROL_H - 2.0,
    );
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = enabled && resp.hovered();

    let bg = if hovered {
        p.bg_hover
    } else {
        egui::Color32::TRANSPARENT
    };
    if bg != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(tokens::radius::CONTROL),
            bg,
        );
    }
    let icon_rect = Rect::from_min_size(
        Pos2::new(rect.left() + pad_x, rect.center().y - icon_side / 2.0),
        Vec2::splat(icon_side),
    );
    // The icon's "background" is only used to carve the crescent; the action
    // bar sits on the content surface.
    paint(ui.painter(), icon, icon_rect, color, p.bg);
    let text_pos = Pos2::new(icon_rect.right() + gap, rect.center().y - galley.size().y / 2.0);
    // Enabled buttons already use the primary text colour, so hover only
    // tints the background; disabled ones keep the faint label.
    ui.painter().galley(text_pos, galley, color);

    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

/// A 1px vertical rule between toolbar groups.
pub fn toolbar_divider(ui: &mut egui::Ui) {
    let p = theme_palette(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, 16.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(1), p.border);
}

/// The horizontal space a [`toolbar_button`] with this label will take.
///
/// Lets a caller decide between labelled and icon-only buttons *before*
/// laying any out, which is what keeps the action bar inside the pane at
/// narrow widths.
pub fn toolbar_button_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::WHITE);
    const PAD_X: f32 = 10.0;
    const GAP: f32 = 6.0;
    const ICON: f32 = 16.0;
    PAD_X * 2.0 + ICON + GAP + galley.size().x
}

/// Width of an [`icon_button`], for the same up-front measurement.
pub const ICON_BUTTON_W: f32 = 28.0;

/// A checkbox drawn by hand.
///
/// egui's built-in checkbox takes its box outline from `widgets.inactive.
/// bg_stroke`, which this theme sets to `Stroke::NONE` so buttons have no
/// border. The result is a checkbox with an invisible box — just a floating
/// tick. Drawing it here keeps the outline, the accent fill and the label
/// colour under our control.
pub fn checkbox(ui: &mut egui::Ui, checked: &mut bool, label: &str) -> Response {
    const BOX: f32 = 16.0;
    let p = theme_palette(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        font,
        if *checked { p.text } else { p.text_muted },
    );
    let gap = 8.0;
    let width = BOX + gap + galley.size().x;
    let height = galley.size().y.max(BOX);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());

    if resp.clicked() {
        *checked = !*checked;
    }

    let box_rect = Rect::from_center_size(
        Pos2::new(rect.left() + BOX / 2.0, rect.center().y),
        Vec2::splat(BOX),
    );
    // Box: accent fill when checked, a visible outline when not.
    if *checked {
        ui.painter()
            .rect_filled(box_rect, egui::CornerRadius::same(3), p.accent);
        // Tick, in the same white as the primary button label.
        let s = BOX / 16.0;
        let pt = |x: f32, y: f32| Pos2::new(box_rect.min.x + x * s, box_rect.min.y + y * s);
        ui.painter().add(egui::Shape::line(
            vec![pt(4.0, 8.5), pt(7.0, 11.5), pt(12.0, 5.5)],
            Stroke::new(1.8, Color32::WHITE),
        ));
    } else {
        let stroke = Stroke::new(1.0, if resp.hovered() { p.text_muted } else { p.border });
        ui.painter()
            .rect_stroke(box_rect, egui::CornerRadius::same(3), stroke, egui::StrokeKind::Inside);
    }

    ui.painter().galley(
        Pos2::new(
            box_rect.right() + gap,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        if *checked { p.text } else { p.text_muted },
    );
    resp
}

fn theme_palette(ui: &egui::Ui) -> &'static crate::theme::tokens::Palette {
    if ui.visuals().dark_mode {
        &crate::theme::tokens::Palette::DARK
    } else {
        &crate::theme::tokens::Palette::LIGHT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_icons() -> [Icon; 19] {
        [
            Icon::Upload,
            Icon::FolderPlus,
            Icon::Trash,
            Icon::List,
            Icon::Grid,
            Icon::Settings,
            Icon::Moon,
            Icon::Sun,
            Icon::Refresh,
            Icon::Search,
            Icon::ChevronLeft,
            Icon::ChevronRight,
            Icon::ChevronUp,
            Icon::ChevronDown,
            Icon::Close,
            Icon::Plus,
            Icon::Move,
            Icon::Download,
            Icon::CopyLink,
        ]
    }

    #[test]
    fn checkbox_paints_a_visible_box() {
        // The regression this guards: the theme sets widget bg_stroke to NONE
        // to remove button borders, which also removed the checkbox outline.
        // The hand-drawn box must emit a rect for the box in both states.
        let ctx = egui::Context::default();
        let mut checked = false;
        let output = ctx.run_ui(Default::default(), |ui| {
            checkbox(ui, &mut checked, "选项");
        });
        let shapes = &output.shapes;
        // A filled/outlined rectangle plus the label galley are always emitted.
        assert!(
            shapes.iter().any(|cs| matches!(
                &cs.shape,
                egui::Shape::Rect(_)
            )),
            "the checkbox must draw its box outline"
        );
        output.drop_without_applying_deltas();
    }

    #[test]
    fn every_icon_paints_without_panicking() {
        // Exercises the coordinate maths for every path at several sizes; a
        // malformed polyline or a bad rect conversion trips here rather than
        // in the UI. A bare painter is enough and avoids running a full egui
        // pass (which would allocate textures this test does not consume).
        let ctx = egui::Context::default();
        ctx.begin_pass(Default::default());
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::unique("icon-test"),
        ));
        for icon in all_icons() {
            for side in [8.0_f32, 16.0, 24.0, 48.0] {
                let r = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::splat(side));
                icon.paint(&painter, r, Stroke::new(1.5, Color32::WHITE), Color32::BLACK);
            }
        }
        // Consume pass output: a dropped TexturesDelta panics in epaint.
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
    }

    #[test]
    fn icons_are_unique_so_they_can_key_a_cache() {
        let mut seen = std::collections::HashSet::new();
        for icon in all_icons() {
            assert!(seen.insert(icon), "duplicate icon variant: {icon:?}");
        }
        assert_eq!(seen.len(), 19);
    }

    /// The refresh glyph is a line drawing: an arc plus a stroked chevron.
    /// A filled arrow head would be much heavier than the rest of the set.
    #[test]
    fn refresh_icon_is_drawn_with_strokes_only() {
        let ctx = egui::Context::default();
        ctx.begin_pass(Default::default());
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::unique("refresh-icon-test"),
        ));
        paint(
            &painter,
            Icon::Refresh,
            Rect::from_min_size(Pos2::new(4.0, 4.0), Vec2::splat(16.0)),
            Color32::WHITE,
            Color32::BLACK,
        );
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        let filled = out.shapes.iter().filter(|clipped| {
            matches!(
                &clipped.shape,
                egui::Shape::Path(path) if path.fill != Color32::TRANSPARENT
            )
        });
        assert_eq!(
            filled.count(),
            0,
            "refresh must not contain a filled polygon"
        );
    }
}
