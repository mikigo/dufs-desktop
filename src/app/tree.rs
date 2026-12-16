//! The left-hand folder tree: lazily loaded nodes and their expanders.

use eframe::egui;
use egui::{Align, Layout, RichText, Sense, Ui};

use crate::i18n;
use crate::remote_path::RemotePath;
use crate::theme::{self, tokens};

use super::App;

pub(super) fn tree_panel(app: &mut App, ui: &mut Ui) {
    let t = i18n::t();
    let p = theme::palette(ui.ctx());

    // Header: a quiet section label above the tree, the way a sidebar group
    // is labelled in Linear. The refresh button belongs to the section, not
    // to the folder list, so it sits on the same line.
    let header_h = tokens::metric::CONTROL_H + 8.0;
    let (header, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), header_h), Sense::hover());
    let mut header_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header.shrink2(egui::vec2(10.0, 4.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    header_ui.label(
        RichText::new(t.navigation.to_uppercase())
            .size(11.0)
            .color(p.text_faint),
    );
    header_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if crate::theme::icons::icon_button(ui, crate::theme::icons::Icon::Refresh, true, t.refresh)
            .clicked()
        {
            app.refresh_current();
        }
    });
    // Section rule, then breathing room before the first row.
    let y = header.bottom();
    ui.painter().hline(
        header.x_range(),
        y,
        egui::Stroke::new(1.0, p.border_hairline),
    );
    ui.add_space(4.0);

    // Copy what the tree needs, then release the borrow of `app.servers` so
    // `app.icons` can be borrowed mutably below.
    let (ready, cwd) = match app.servers.get(app.active) {
        Some(server) => (server.is_ready(), server.cwd.clone()),
        None => {
            ui.add_space(8.0);
            ui.label(
                RichText::new(t.no_servers)
                    .size(tokens::font::CAPTION)
                    .color(p.text_faint),
            );
            return;
        }
    };
    if !ready {
        ui.add_space(8.0);
        ui.label(
            RichText::new(t.browse_after_connect)
                .size(tokens::font::CAPTION)
                .color(p.text_faint),
        );
        return;
    }
    let mut clicked: Option<(RemotePath, bool)> = None;
    let mut open_path: Option<RemotePath> = None;
    let icons = &mut app.icons;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Keep rows flush with the panel edges so their hover pill reads
            // as one continuous column rather than floating chips.
            ui.spacing_mut().item_spacing.y = 1.0;
            let roots = app.servers[app.active].tree_root.clone();
            for root in &roots {
                draw_tree_node(
                    icons,
                    root,
                    root.children.as_deref(),
                    0,
                    &cwd,
                    &mut clicked,
                    &mut open_path,
                    ui,
                );
            }
        });

    if let Some((path, expand)) = clicked {
        app.toggle_tree(&path, expand);
    }
    if let Some(path) = open_path {
        app.navigate(path, true);
    }
}

/// How the tree row renders its expander.
///
/// A folder whose children have not been fetched yet still shows an expander:
/// that is what a file manager does, and hiding it until the first load makes
/// every unvisited folder look empty.
enum Expander {
    Collapsed,
    Expanded,
    Loading,
    /// Loaded and genuinely empty — no expander.
    Leaf,
}

fn expander_state(
    children: Option<&[crate::state::TreeNode]>,
    expanded: bool,
    loading: bool,
) -> Expander {
    if loading {
        return Expander::Loading;
    }
    match children {
        // Not loaded yet: assume it may have children.
        None => Expander::Collapsed,
        Some([]) => Expander::Leaf,
        Some(_) => {
            if expanded {
                Expander::Expanded
            } else {
                Expander::Collapsed
            }
        }
    }
}

/// Draw one tree row plus, if expanded, its children.
///
/// The row is painted as a single widget instead of a label inside a button:
/// that keeps the hover pill, the chevron and the icon on exact, shared
/// baselines, which a stack of default widgets cannot promise.
#[allow(clippy::too_many_arguments)]
fn draw_tree_node(
    icons: &mut crate::icons::IconCache,
    node: &crate::state::TreeNode,
    children: Option<&[crate::state::TreeNode]>,
    depth: usize,
    cwd: &RemotePath,
    clicked: &mut Option<(RemotePath, bool)>,
    open_path: &mut Option<RemotePath>,
    ui: &mut Ui,
) {
    let p = theme::palette(ui.ctx());
    let selected = &node.path == cwd;
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), tokens::metric::TREE_ROW_H),
        Sense::click(),
    );
    if selected {
        ui.painter().rect_filled(
            rect.shrink2(egui::vec2(6.0, 2.0)),
            egui::CornerRadius::same(tokens::radius::CONTROL),
            p.bg_selected,
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(
            rect.shrink2(egui::vec2(6.0, 2.0)),
            egui::CornerRadius::same(tokens::radius::CONTROL),
            p.bg_hover,
        );
    }

    let state = expander_state(children, node.expanded, node.loading);
    let indent = rect.left() + 10.0 + depth as f32 * tokens::metric::TREE_INDENT;
    let arrow_rect =
        egui::Rect::from_center_size(egui::pos2(indent + 6.0, rect.center().y), egui::Vec2::splat(16.0));
    let arrow_resp = ui.interact(
        arrow_rect,
        ui.scope_id().with(("tree-expander", &node.path)),
        Sense::click(),
    );
    paint_expander(ui, arrow_rect, &state, arrow_resp.hovered(), p);
    if arrow_resp.clicked() {
        *clicked = Some((node.path.clone(), !node.expanded));
    }

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(indent + 26.0, rect.center().y),
        egui::Vec2::splat(tokens::metric::LIST_ICON + 2.0),
    );
    let mut icon_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(icon_rect)
            .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
    );
    let type_label = icons.type_label(&node.name, true);
    icons.show(&mut icon_ui, &node.name, true, &type_label);

    let text_rect = egui::Rect::from_min_max(
        egui::pos2(icon_rect.right() + 6.0, rect.top()),
        egui::pos2(rect.right() - 8.0, rect.bottom()),
    );
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    text_ui.set_clip_rect(text_rect);
    text_ui.add(
        egui::Label::new(
            RichText::new(&node.name)
                .size(tokens::font::BODY)
                .color(if selected { p.accent } else { p.text }),
        )
        .truncate()
        .selectable(false),
    );

    let on_arrow = resp
        .interact_pointer_pos()
        .is_some_and(|pos| arrow_rect.contains(pos));
    if resp.clicked() && !on_arrow {
        *open_path = Some(node.path.clone());
    }
    if resp.double_clicked() {
        *clicked = Some((node.path.clone(), true));
    }

    if node.expanded
        && let Some(children) = children
    {
        for child in children {
            draw_tree_node(
                icons,
                child,
                child.children.as_deref(),
                depth + 1,
                cwd,
                clicked,
                open_path,
                ui,
            );
        }
    }
}

/// Paint the expand/collapse chevron into a fixed 16pt box.
///
/// Painted rather than drawn from a glyph: the triangle then has exact,
/// DPI-independent dimensions and sits centred in a fixed hit area, which
/// unicode arrows do not (they vary in width between fonts).
fn paint_expander(
    ui: &Ui,
    rect: egui::Rect,
    state: &Expander,
    hovered: bool,
    p: &tokens::Palette,
) {
    let centre = rect.center();
    let color = if hovered { p.text } else { p.text_muted };
    match state {
        Expander::Leaf => {}
        Expander::Loading => {
            // Small dot while the folder listing is in flight.
            ui.painter().circle_filled(centre, 2.0, p.text_faint);
        }
        Expander::Collapsed => {
            let h = 7.0;
            let w = 6.0;
            let points = vec![
                egui::pos2(centre.x - w * 0.4, centre.y - h * 0.55),
                egui::pos2(centre.x + w * 0.7, centre.y),
                egui::pos2(centre.x - w * 0.4, centre.y + h * 0.55),
            ];
            ui.painter()
                .add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
        }
        Expander::Expanded => {
            let h = 6.0;
            let w = 7.0;
            let points = vec![
                egui::pos2(centre.x - w * 0.55, centre.y - h * 0.4),
                egui::pos2(centre.x + w * 0.55, centre.y - h * 0.4),
                egui::pos2(centre.x, centre.y + h * 0.7),
            ];
            ui.painter()
                .add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
        }
    }
}
