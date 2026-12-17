//! The file listing: list and icon views, the drag-select layer, and the
//! context menus they share.

use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{Align, Layout, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};

use crate::i18n;
use crate::remote_path::RemotePath;
use crate::state::{ConnStatus, Entry, SearchHit, SortKey};
use crate::theme::tokens;
use crate::theme;

use super::{App, Dialogs, Marquee, ServerForm, ViewMode};
pub(super) fn file_panel(app: &mut App, ui: &mut Ui) {
    let Some(server) = app.servers.get(app.active) else {
        no_server_placeholder(app, ui);
        return;
    };
    // Copy out the fields we need so the borrow of `app.servers` ends before
    // the placeholder (which takes `&mut App`) runs.
    let (status, ready) = (server.status, server.is_ready());
    if !ready {
        match status {
            ConnStatus::Connecting => {
                ui.centered_and_justified(|ui| {
                    ui.spinner();
                });
            }
            _ => {
                no_server_placeholder(app, ui);
            }
        }
        return;
    }

    // Snapshot what the toolbar needs; `app` is mutated by its callbacks, so
    // holding a `&ServerState` across them will not borrow-check.
    let (upload_enabled, delete_enabled, has_selection, is_readonly, protected) = {
        let server = &app.servers[app.active];
        let protected = server.cwd_is_protected() || server.selection_is_protected();
        (
            // Uploading into /backup is allowed; it is the existing backups
            // that must stay put.
            server.allow_upload,
            server.allow_delete && !server.selection.is_empty() && !protected,
            !server.selection.is_empty(),
            server.user.is_some() && !server.allow_upload,
            protected,
        )
    };
    // Moving needs write access, not delete: dufs gates MOVE behind upload.
    let move_enabled = upload_enabled && has_selection && !protected;
    // "Copy link" describes a single item, so it only enables for an
    // unambiguous selection. Downloading has no server-side permission of its
    // own: any readable entry can be fetched.
    let single_selected = app.single_selected_entry();
    let download_enabled = has_selection;

    let t = i18n::t();
    let p = theme::palette(ui.ctx());
    // Zero the parent's vertical item spacing before the bar: it would
    // otherwise add a gap *after* the bar, between it and the table header.
    ui.spacing_mut().item_spacing.y = 0.0;
    let bar = egui::Frame::NONE
        .fill(p.bg)
        .inner_margin(egui::Margin::symmetric(12, 0));
    bar.show(ui, |ui| {
        // A horizontal row costs `item_spacing.y` inside the bar; zero it so
        // the bar keeps the 44pt height the tokens promise.
        ui.spacing_mut().item_spacing.y = 0.0;
        let pad = (tokens::metric::ACTION_H - tokens::metric::CONTROL_H) / 2.0;
        ui.add_space(pad);
        ui.horizontal(|ui| {
            use crate::theme::icons::{icon_button, toolbar_button, toolbar_divider, Icon};
            ui.spacing_mut().item_spacing.x = 4.0;
            // The bar lists the row actions in the same order as the context
            // menu, so the two surfaces teach each other. On a narrow window
            // six labels plus the view switch do not fit, so the selection
            // actions fall back to icon-only rather than spilling past the
            // pane edge. Every action wears the same quiet style — deletion
            // is not coloured differently, so the bar reads as peers.
            let labelled = labels_fit(ui, t);
            let action = |ui: &mut Ui, icon: Icon, label: &str, enabled: bool, hint: &str| {
                if labelled {
                    toolbar_button(ui, icon, label, enabled, hint)
                } else {
                    icon_button(ui, icon, enabled, hint)
                }
            };
            if toolbar_button(
                ui,
                Icon::Upload,
                t.upload,
                upload_enabled,
                t.upload_hint,
            )
            .clicked()
                && let Some(files) = rfd::FileDialog::new().pick_files()
            {
                for f in files {
                    app.start_upload(f);
                }
            }
            if toolbar_button(
                ui,
                Icon::FolderPlus,
                t.new_folder,
                upload_enabled,
                t.toolbar_new_folder_hint,
            )
            .clicked()
            {
                app.dialogs = Dialogs::NewFolder(String::new());
            }
            toolbar_divider(ui);
            if action(
                ui,
                Icon::Download,
                t.download,
                download_enabled,
                t.download_hint,
            )
            .clicked()
            {
                let selected = app.selected_entries();
                app.download_selection(&selected);
            }
            if action(ui, Icon::Trash, t.delete, delete_enabled, t.delete_hint).clicked()
            {
                app.dialogs = Dialogs::ConfirmDelete {
                    paths: app
                        .servers
                        .get(app.active)
                        .map(|s| s.selection.iter().cloned().collect())
                        .unwrap_or_default(),
                };
            }
            if action(
                ui,
                Icon::Move,
                t.move_rename,
                move_enabled,
                t.move_hint,
            )
            .clicked()
            {
                app.open_move_dialog();
            }
            // A link describes one item, so this only enables for an
            // unambiguous selection.
            if action(
                ui,
                Icon::CopyLink,
                t.copy_link,
                single_selected.is_some(),
                t.copy_link_hint,
            )
            .clicked()
                && let Some(entry) = &single_selected
                && let Some(url) = app
                    .servers
                    .get(app.active)
                    .map(|s| s.config.link_for(&entry.path, entry.is_dir))
            {
                ui.ctx().copy_text(url.clone());
                app.set_status(i18n::t().copied_link(&url), false);
            }
            if is_readonly {
                ui.label(
                    RichText::new(t.readonly)
                        .size(tokens::font::CAPTION)
                        .color(p.text_faint),
                );
            }
            // The right side holds the pane's own controls; the selection
            // count lives in the status bar only, so it is not said twice.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (next_icon, next_hint) = match app.ui.view_mode {
                    ViewMode::List => (Icon::Grid, t.switch_to_icons),
                    ViewMode::Icons => (Icon::List, t.switch_to_list),
                };
                if crate::theme::icons::icon_button(ui, next_icon, true, next_hint).clicked() {
                    let next = match app.ui.view_mode {
                        ViewMode::List => ViewMode::Icons,
                        ViewMode::Icons => ViewMode::List,
                    };
                    app.set_view_mode(next);
                }
            });
        });
        ui.add_space(pad);
    });
    ui.add_space(1.0);

    let searching = app
        .servers
        .get(app.active)
        .is_some_and(|s| s.search_results.is_some());

    if let Some(server) = app.servers.get(app.active) {
        if server.listing_loading && server.entries.is_empty() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t.loading);
            });
            return;
        }
    }

    if let Some(entries) = app
        .servers
        .get(app.active)
        .and_then(|s| s.search_results.clone())
    {
        let _ = searching;
        search_table(app, ui, &entries);
    } else {
        // The marquee layer has to be registered *before* the rows, so the
        // rows stay the click target and the layer only wins the drag; see
        // [`FilePanel::begin`]. It leaves the table header alone so dragging
        // there cannot start a selection.
        let panel = FilePanel::begin(ui, app);
        let rects = match app.ui.view_mode {
            ViewMode::List => file_table(app, ui),
            ViewMode::Icons => file_icons(app, ui),
        };
        panel.finish(app, ui, rects);
        handle_drop(app, ui);
    }
}

/// The listing's rubber-band layer: a background widget registered before the
/// rows are drawn.
///
/// Hit-testing in egui reports a click target and a drag target separately
/// when they are on different widgets. Registering this first makes the row
/// the click target on top and this layer the drag target behind it, which
/// gives the gestures their meaning: a click selects a row as before, while a
/// drag anywhere in the listing draws a selection band.
struct FilePanel {
    /// The drag target: the listing body, minus the scroll bar.
    band: egui::Response,
    /// The visible listing. Bands are clamped to the body within it.
    area: egui::Rect,
    /// Height of the header that bands must stay below (0 in the icon view).
    header: f32,
    /// Modifiers held when the button went down. The drag only becomes
    /// decided a few points later, and by then the user may have let go of
    /// Ctrl — what matters is how the gesture started.
    press_modifiers: Option<egui::Modifiers>,
}

impl FilePanel {
    /// Register the layer and, if this frame continues a drag, work out the
    /// band. The views read `marquee_scroll` from `UiState` and apply it from
    /// inside their own scroll container.
    fn begin(ui: &mut Ui, app: &App) -> Self {
        let area = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        let header = match app.ui.view_mode {
            ViewMode::List => tokens::metric::HEADER_H,
            // The icon grid has no header; its first row starts right below
            // the toolbar separator.
            ViewMode::Icons => 0.0,
        };
        // The header keeps its own widgets (the column sort labels); the
        // scroll bar gets its own too, and leaving it out keeps `clicked()`
        // — which clears the selection — from firing on a scroll-bar click.
        let body_top = area.top() + header;
        let body_bottom = (area.bottom() - ui.spacing().scroll.bar_width).max(body_top);
        let band = ui.interact(
            egui::Rect::from_x_y_ranges(area.x_range(), body_top..=body_bottom),
            ui.scope_id().with("listing-marquee"),
            Sense::click_and_drag(),
        );

        // `is_pointer_button_down_on` is true from the press onwards,
        // including through the undecided click-or-drag window. The `!dragged`
        // half keeps this to that first frame, so a modifier pressed halfway
        // through a drag does not retroactively make the gesture additive.
        let pressed_now = band.is_pointer_button_down_on() && !band.dragged();
        let press_modifiers = pressed_now.then(|| ui.input(|i| i.modifiers));

        Self {
            band,
            area,
            header,
            press_modifiers,
        }
    }

    /// The listing body: the area without the header.
    fn body(&self) -> egui::Rect {
        egui::Rect::from_min_max(
            egui::pos2(self.area.left(), self.area.top() + self.header),
            self.area.max,
        )
    }

    /// Apply the gesture once the rows have been laid out, then draw the band.
    fn finish(self, app: &mut App, ui: &mut Ui, rects: Vec<(RemotePath, egui::Rect)>) {
        let body = self.body();
        // A drag that passed egui's click/drag threshold this frame starts
        // the gesture. `press_origin` is the true press point: by the time
        // the drag is decided the pointer has already moved.
        if app.ui.marquee.is_none() && self.band.drag_started_by(egui::PointerButton::Primary) {
            let (original, base) = app
                .servers
                .get(app.active)
                .map(|s| (s.selection.clone(), s.selection.clone()))
                .unwrap_or_default();
            let start = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| self.band.interact_pointer_pos())
                .unwrap_or_else(|| self.area.center());
            let modifiers = self
                .press_modifiers
                .unwrap_or_else(|| ui.input(|i| i.modifiers));
            app.ui.marquee = Some(Marquee {
                start,
                original,
                base,
                // Ctrl/Cmd and Shift both extend, the way they do for a click.
                additive: modifiers.command || modifiers.shift,
                seen: Vec::new(),
            });
        }

        // Auto-scroll: speed scales with how far past the edge the pointer
        // is. The views already applied this frame's delta when they read
        // `marquee_scroll`; the value is only stored here because the pointer
        // position is known before they draw.
        let scroll = ui.ctx().pointer_latest_pos().and_then(|p| {
            app.ui.marquee.as_ref()?;
            // `Ui::scroll_with_delta` is inverted relative to the scroll
            // offset: a negative y scrolls the content up, i.e. reveals what
            // is below. Above the body therefore means "scroll up".
            if p.y < body.top() {
                Some(EDGE_SCROLL_SPEED * ((body.top() - p.y) / EDGE_ZONE).clamp(0.0, 1.0))
            } else if p.y > body.bottom() {
                Some(-EDGE_SCROLL_SPEED * ((p.y - body.bottom()) / EDGE_ZONE).clamp(0.0, 1.0))
            } else {
                None
            }
        });
        app.ui.marquee_scroll = scroll;
        if scroll.is_some() {
            ui.ctx().request_repaint();
        }

        // Empty space: a click clears the selection, a right-click offers the
        // actions that do not need one.
        let t = i18n::t();
        self.band.context_menu(|ui| {
            if ui.button(t.new_folder).clicked() {
                app.dialogs = Dialogs::NewFolder(String::new());
                ui.close();
            }
            if ui.button(t.select_all).clicked() {
                if let Some(state) = app.servers.get_mut(app.active) {
                    state.selection = state.entries.iter().map(|e| e.path.clone()).collect();
                    state.anchor = state.entries.first().map(|e| e.path.clone());
                }
                ui.close();
            }
            if ui.button(t.refresh).clicked() {
                app.refresh_current();
                ui.close();
            }
        });

        let Some(mut marquee) = app.ui.marquee.clone() else {
            // A press that never became a drag is a plain click. On a row it
            // reaches `click_row` through the row itself (the row is the click
            // target); here it can only be a click on empty space.
            if self.band.clicked()
                && let Some(state) = app.servers.get_mut(app.active)
            {
                state.selection.clear();
                state.anchor = None;
            }
            return;
        };

        // The band is recomputed here rather than in `begin` so the very
        // first frame of the gesture already applies and paints it.
        let Some(pos) = ui.ctx().pointer_latest_pos() else {
            return;
        };
        let end = egui::pos2(
            pos.x.clamp(self.area.left(), self.area.right()),
            pos.y.clamp(body.top(), body.bottom()),
        );
        let band = egui::Rect::from_two_pos(marquee.start, end);

        // `seen` accumulates the rows the band has covered so auto-scrolling
        // past them keeps them selected.
        update_seen(&mut marquee.seen, &rects, band);

        if let Some(state) = app.servers.get_mut(app.active) {
            // `seen` is in listing order, so the anchor is the first covered
            // row.
            state.marquee_select(&marquee.seen, &marquee.base, marquee.additive);
        }

        // `drag_stopped` covers the release; `!primary_down` also covers an
        // abort (egui drops a drag on Esc without sending a release).
        let ending = !ui.input(|i| i.pointer.primary_down())
            || self.band.drag_stopped_by(egui::PointerButton::Primary);
        if ending {
            app.ui.marquee = None;
            app.ui.marquee_scroll = None;
        } else {
            app.ui.marquee = Some(marquee);
            ui.ctx().request_repaint();
        }

        let p = theme::palette(ui.ctx());
        let painter = ui.painter_at(self.area);
        painter.rect_filled(
            band,
            egui::CornerRadius::same(crate::theme::tokens::radius::CONTROL),
            p.accent.gamma_multiply(0.16),
        );
        painter.rect_stroke(
            band,
            egui::CornerRadius::same(crate::theme::tokens::radius::CONTROL),
            egui::Stroke::new(1.0, p.accent),
            egui::StrokeKind::Inside,
        );
    }
}

/// Auto-scroll speed at the very edge, in points per second.
const EDGE_SCROLL_SPEED: f32 = 900.0;
/// How far past the edge the pointer must be for auto-scroll to reach full
/// speed.
const EDGE_ZONE: f32 = 120.0;

/// Fold this frame's row hits into the marquee's accumulated set.
///
/// Rows still on screen but outside the band are dropped, so shrinking the
/// band deselects them — Explorer does the same. Rows scrolled out of view
/// cannot be hit-tested and stay, which is what lets a drag past the bottom
/// of the viewport keep the whole range selected. The result is kept in
/// listing order, so the anchor is the first row the band touched rather
/// than whichever row the pointer happened to enter first.
pub(super) fn update_seen(seen: &mut Vec<RemotePath>, rows: &[(RemotePath, egui::Rect)], band: egui::Rect) {
    let on_screen = |path: &RemotePath| rows.iter().any(|(p, _)| p == path);
    let covered = |path: &RemotePath| {
        rows.iter()
            .any(|(p, rect)| p == path && rect.intersects(band))
    };
    seen.retain(|path| !on_screen(path) || covered(path));
    for (path, rect) in rows {
        if rect.intersects(band) && !seen.contains(path) {
            seen.push(path.clone());
        }
    }
    seen.sort_by_key(|path| {
        rows.iter()
            .position(|(p, _)| p == path)
            .unwrap_or(usize::MAX)
    });
}

/// Whether the action bar can afford labelled buttons.
///
/// The bar lays out, left to right: upload, new folder, a divider, then the
/// four selection actions, and on the right the view switch. When the six
/// labels plus that switch do not fit the pane, the selection actions shrink
/// to icons (the two create actions are the ones a user looks for by name and
/// always keep their labels).
fn labels_fit(ui: &egui::Ui, t: &crate::i18n::Strings) -> bool {
    use crate::theme::icons::{ICON_BUTTON_W, toolbar_button_width};
    // Six labels, five gaps, two dividers and the view switch.
    const GAP: f32 = 4.0;
    let labels = [
        t.upload,
        t.new_folder,
        t.download,
        t.delete,
        t.move_rename,
        t.copy_link,
    ];
    let labelled: f32 = labels
        .iter()
        .map(|label| toolbar_button_width(ui, label))
        .sum::<f32>()
        + GAP * (labels.len() - 1) as f32;
    let needed = labelled + 2.0 * (1.0 + GAP) + ICON_BUTTON_W + 24.0;
    ui.available_width() >= needed
}

fn no_server_placeholder(app: &mut App, ui: &mut Ui) {
    let t = i18n::t();
    ui.vertical_centered(|ui| {
        ui.add_space(80.0);
        ui.heading(t.no_servers_heading);
        ui.add_space(8.0);
        ui.label(t.no_servers_body);
        ui.add_space(16.0);
        if ui.button(t.add_server_dots).clicked() {
            app.dialogs = Dialogs::AddServer(ServerForm::default());
        }
        // Clone the error out first: the retry button needs `&mut app`.
        let error = app
            .servers
            .get(app.active)
            .and_then(|s| s.error.clone());
        if let Some(err) = error {
            ui.add_space(16.0);
            ui.colored_label(ui.visuals().error_fg_color, err);
            if ui.button(t.retry_connect).clicked() {
                app.connect(app.active);
            }
        }
    });
}

fn handle_drop(app: &mut App, ui: &mut Ui) {
    // egui 0.38 exposes dropped files as trait objects; `.path()` is the
    // portable way to get a native path (absolute on desktop, name-only on web).
    let dropped: Vec<PathBuf> = ui.ctx().input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path().to_path_buf())
            .collect()
    });
    if !dropped.is_empty() {
        // `start_upload` handles both files and folders, so a dropped tree
        // keeps its structure instead of collapsing to one level.
        for path in dropped {
            app.start_upload(path);
        }
    }
}

/// Walk a local directory tree, collecting files with their directory chain
/// relative to the walked root.
///
/// Symlinked directories are skipped: following them can loop forever, and a
/// link to a parent would upload the tree repeatedly.
pub(super) fn collect_files(
    dir: &Path,
    files: &mut Vec<(PathBuf, Vec<String>)>,
    rel: &mut Vec<String>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                rel.push(name.to_owned());
                collect_files(&path, files, rel);
                rel.pop();
            }
        } else if ft.is_file() {
            files.push((path, rel.clone()));
        }
    }
}

/// Draw the list view and return the path/rect of every visible row, for the
/// marquee hit-test.
fn file_table(app: &mut App, ui: &mut Ui) -> Vec<(RemotePath, egui::Rect)> {
    let (can_delete, can_move, mut sort, entries, selection) = {
        let Some(server) = app.servers.get(app.active) else {
            return Vec::new();
        };
        let protected = server.cwd_is_protected();
        (
            server.allow_delete && !protected,
            server.allow_upload && !protected,
            server.sort,
            server.entries.clone(),
            server.selection.clone(),
        )
    };
    // Disjoint field borrow: the icon cache is mutated while rows are drawn,
    // independently of `app.servers`.
    let icons = &mut app.icons;

    let mut clicked_row: Option<(RemotePath, bool, bool)> = None;
    let mut opened: Option<Entry> = None;
    let mut download_selection = false;
    let mut delete_selected = false;
    let mut move_selection = false;
    let mut copy_link: Option<(RemotePath, bool)> = None;

    // Read once: `ui` is mutably borrowed by the table below, so the modifier
    // state cannot be queried from inside the row closure.
    let mods = ui.input(|i| i.modifiers);
    let mut last_click = app.ui.last_click.take();

    let height = ui.available_height() - 4.0;
    ui.set_min_height(height);

    // Column widths: the three trailing columns are fixed so they are always
    // visible; the name column takes whatever is left. `resizable(false)`
    // matters too: with resizable columns egui persists the dragged widths in
    // its memory, and a stale wide name column silently pushes 类型/大小 off
    // the right edge.
    let scroll = app.ui.marquee_scroll;
    let mut rows: Vec<(RemotePath, egui::Rect)> = Vec::new();
    let table_p = theme::palette(ui.ctx());
    TableBuilder::new(ui)
        .id_salt("file-table")
        // No zebra stripes: with four columns the alternating fill competed
        // with the rows themselves, and the hairlines already carry the eye
        // across a wide window.
        .striped(false)
        .resizable(false)
        // Make the whole row respond to clicks so selection and double-click
        // work anywhere on the row, not only on the name label.
        .sense(Sense::click())
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().at_least(tokens::metric::COL_NAME_MIN_W).clip(true))
        .column(Column::exact(tokens::metric::COL_MTIME_W).clip(true))
        // Type names are shell descriptions like "Microsoft Word 文档"; give
        // them enough room to be recognisable, and let long ones ellipsise.
        .column(Column::exact(tokens::metric::COL_TYPE_W).clip(true))
        .column(Column::exact(tokens::metric::COL_SIZE_W))
        .min_scrolled_height(0.0)
        .header(tokens::metric::HEADER_H, |mut header| {
            let t = i18n::t();
            let caption = tokens::font::CAPTION;
            // `None` marks a column that is not a sort key.
            for (label, key) in [
                (t.col_name, Some(SortKey::Name)),
                (t.col_mtime, Some(SortKey::Mtime)),
                (t.col_type, None),
                (t.col_size, Some(SortKey::Size)),
            ] {
                header.col(|ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    let Some(key) = key else {
                        // Type is not a sort key, so it gets a plain label.
                        ui.label(
                            RichText::new(label)
                                .size(caption)
                                .color(table_p.text_faint),
                        );
                        return;
                    };
                    let active = sort.key == key;
                    let color = if active { table_p.text } else { table_p.text_faint };
                    let arrow = if active {
                        match sort.order {
                            crate::state::SortOrder::Asc => "↑",
                            crate::state::SortOrder::Desc => "↓",
                        }
                    } else {
                        ""
                    };
                    // Numeric columns hang their labels over the right edge,
                    // where the numbers below them live.
                    if key == SortKey::Size {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if active {
                                ui.label(
                                    RichText::new(arrow)
                                        .size(caption)
                                        .color(table_p.text_faint),
                                );
                            }
                            if ui
                                .add(
                                    egui::Label::new(RichText::new(label).size(caption).color(color))
                                        .sense(Sense::click()),
                                )
                                .clicked()
                            {
                                sort.toggle(key);
                            }
                        });
                        return;
                    }
                    // Always render the label; the same widget doubles as the
                    // sort toggle, so it must be created whether or not it is
                    // clicked (an early return here would leave the cell blank).
                    if ui
                        .add(
                            egui::Label::new(RichText::new(label).size(caption).color(color))
                                .sense(Sense::click()),
                        )
                        .clicked()
                    {
                        sort.toggle(key);
                    }
                    if active {
                        ui.label(
                            RichText::new(arrow)
                                .size(caption)
                                .color(table_p.text_faint),
                        );
                    }
                });
            }
        })
        .body(|mut body| {
            // A marquee drag scrolls the viewport from the inside: the table
            // owns a virtualised scroll area, so a delta applied from outside
            // it is not seen here.
            if let Some(delta) = scroll {
                body.ui_mut().scroll_with_delta(egui::vec2(0.0, delta));
            }
            body.rows(tokens::metric::ROW_H, entries.len(), |mut row| {
                let idx = row.index();
                let entry = &entries[idx];
                let selected = selection.contains(&entry.path);
                row.set_selected(selected);
                row.col(|ui| {
                    // Labels are selectable by default, and a selectable label
                    // senses drags — it would sit on top of the marquee layer
                    // and swallow drags that start on text. Only the marquee
                    // needs drags here, so one style override covers the row.
                    ui.style_mut().interaction.selectable_labels = false;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let label = icons.type_label(&entry.name, entry.is_dir);
                        icons.show(ui, &entry.name, entry.is_dir, &label);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&entry.name).size(tokens::font::BODY),
                            )
                                .truncate()
                                .selectable(false),
                        );
                    });
                });
                row.col(|ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    // Dates are data: monospace keeps every row's digits in the
                    // same columns, which is what makes a table read as calm.
                    ui.label(
                        RichText::new(theme::format_mtime(entry.mtime))
                            .monospace()
                            .size(tokens::font::MONO)
                            .color(table_p.text_muted),
                    );
                });
                row.col(|ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    let label = icons.type_label(&entry.name, entry.is_dir);
                    ui.add(
                        egui::Label::new(
                            RichText::new(label)
                                .size(tokens::font::CAPTION)
                                .color(table_p.text_muted),
                        )
                        .truncate(),
                    );
                });
                row.col(|ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if entry.is_dir {
                            ui.label(
                                RichText::new("—")
                                    .size(tokens::font::MONO)
                                    .color(table_p.text_faint),
                            );
                        } else {
                            ui.label(
                                RichText::new(theme::format_size(entry.size))
                                    .monospace()
                                    .size(tokens::font::MONO)
                                    .color(table_p.text_muted),
                            );
                        }
                    });
                });
                // `row.response()` is only valid once every column has been
                // laid out, so it is read after the last `col`. The row-level
                // response has a stable id across frames, which is what egui
                // needs to detect a double-click.
                let row_resp = row.response();
                rows.push((entry.path.clone(), row_resp.rect));
                if row_resp.clicked() {
                    // `command` is Ctrl on Windows/Linux and Cmd on macOS,
                    // the modifier each platform uses for multi-select.
                    clicked_row = Some((entry.path.clone(), mods.command, mods.shift));
                }
                // A right-click inside the selection leaves it alone, so the
                // menu acts on every selected item; on an unselected row it
                // moves the selection there, like Explorer.
                if row_resp.secondary_clicked() && !selected {
                    clicked_row = Some((entry.path.clone(), false, false));
                }
                if row_resp.clicked() {
                    // Second click on the same row within the double-click
                    // window opens it. Tracked manually because the row
                    // response is rebuilt each frame, so egui's own
                    // `double_clicked` cannot see both clicks.
                    let now = std::time::Instant::now();
                    if let Some((path, at)) = &last_click
                        && path == &entry.path
                        && now.duration_since(*at) < std::time::Duration::from_millis(400)
                    {
                        opened = Some(entry.clone());
                        last_click = None;
                    } else {
                        last_click = Some((entry.path.clone(), now));
                    }
                }
                row_resp.context_menu(|ui| {
                    let t = i18n::t();
                    if ui.button(t.open).clicked() {
                        opened = Some(entry.clone());
                        ui.close();
                    }
                    // Downloading follows the selection, so a right-click
                    // that kept a multi-selection downloads all of it.
                    let selected_count = selection.len();
                    let download_label = if selected_count > 1 {
                        t.download_n(selected_count)
                    } else if entry.is_dir {
                        t.download_zip.into()
                    } else {
                        t.download.into()
                    };
                    if ui.button(download_label).clicked() {
                        download_selection = true;
                        ui.close();
                    }
                    if ui
                        .add_enabled(can_delete, egui::Button::new(t.delete))
                        .clicked()
                    {
                        delete_selected = true;
                        ui.close();
                    }
                    if ui
                        .add_enabled(can_move, egui::Button::new(t.move_rename))
                        .clicked()
                    {
                        // Act on the whole selection, like a file manager.
                        move_selection = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(t.copy_link).clicked() {
                        copy_link = Some((entry.path.clone(), entry.is_dir));
                        ui.close();
                    }
                });
            });
        });

    app.ui.last_click = last_click;
    if let Some(state) = app.servers.get_mut(app.active) {
        if state.sort != sort {
            state.sort = sort;
            state.sort_entries();
        }
    }
    if let Some((path, ctrl, shift)) = clicked_row {
        if let Some(state) = app.servers.get_mut(app.active) {
            state.click_row(&path, ctrl, shift);
        }
    }
    if let Some(entry) = opened {
        open_entry(app, &entry);
    }
    if download_selection {
        let selected = app.selected_entries();
        app.download_selection(&selected);
    }
    if delete_selected {
        app.dialogs = Dialogs::ConfirmDelete {
            paths: app
                .servers
                .get(app.active)
                .map(|s| s.selection.iter().cloned().collect())
                .unwrap_or_default(),
        };
    }
    if let Some((path, is_dir)) = copy_link {
        // A link rather than a path: the same URL the client requests, so it
        // can be pasted into a browser or a chat message unchanged.
        let url = app
            .servers
            .get(app.active)
            .map(|server| server.config.link_for(&path, is_dir));
        if let Some(url) = url {
            ui.ctx().copy_text(url.clone());
            app.set_status(i18n::t().copied_link(&url), false);
        }
    }
    if move_selection {
        app.open_move_dialog();
    }
    rows
}

/// Icon (thumbnail) view: a wrapped grid of large icons with the name below.
///
/// Shares the selection / double-click / context-menu behaviour of the list
/// view; only the layout differs.
pub(super) fn file_icons(app: &mut App, ui: &mut Ui) -> Vec<(RemotePath, egui::Rect)> {
    let (can_delete, can_move, entries, selection) = {
        let Some(server) = app.servers.get(app.active) else {
            return Vec::new();
        };
        let protected = server.cwd_is_protected();
        (
            server.allow_delete && !protected,
            server.allow_upload && !protected,
            server.entries.clone(),
            server.selection.clone(),
        )
    };
    let icons = &mut app.icons;
    let mut clicked_row: Option<(RemotePath, bool, bool)> = None;
    let mut opened: Option<Entry> = None;
    let mut download_selection = false;
    let mut delete_selected = false;
    let mut move_selection = false;
    let mut copy_link: Option<(RemotePath, bool)> = None;
    let mods = ui.input(|i| i.modifiers);
    let mut last_click = app.ui.last_click.take();
    let scroll = app.ui.marquee_scroll;
    let mut tiles: Vec<(RemotePath, egui::Rect)> = Vec::new();

    // A responsive grid. The column count is derived from the pane width
    // measured *outside* the scroll view: the scroll view's own width can lag
    // a frame behind a resize, which used to leave a wide empty strip on the
    // right. Rows are laid out explicitly from `chunks` so a row can never
    // wrap early and strand space at the edge.
    const GAP: f32 = 8.0;
    let min_tile = tokens::metric::TILE_W;
    let tile_h = tokens::metric::TILE_H;
    let p = theme::palette(ui.ctx());
    // Keep the last column clear of the overlay scrollbar.
    let avail = (ui.available_width() - ui.spacing().scroll.bar_width - 6.0).max(min_tile);
    let cols = (((avail + GAP) / (min_tile + GAP)).floor() as usize).max(1);
    let tile_w = (avail - GAP * (cols as f32 - 1.0)) / cols as f32;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(delta) = scroll {
                ui.scroll_with_delta(egui::vec2(0.0, delta));
            }
            ui.add_space(10.0);
            // Same reason as the list view: a selectable name would sense
            // drags and sit on top of the marquee layer.
            ui.style_mut().interaction.selectable_labels = false;
            for chunk in entries.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for entry in chunk {
                    let selected = selection.contains(&entry.path);
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(tile_w, tile_h),
                        Sense::click(),
                    );
                    tiles.push((entry.path.clone(), rect));

                    // Highlight the whole tile when selected or hovered.
                    let bg = if selected {
                        p.bg_selected
                    } else if resp.hovered() {
                        p.bg_hover
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    if bg != egui::Color32::TRANSPARENT {
                        ui.painter().rect_filled(
                            rect,
                            egui::CornerRadius::same(tokens::radius::CARD),
                            bg,
                        );
                    }

                    // Icon, centred horizontally in the tile's upper half.
                    let icon_rect = egui::Rect::from_center_size(
                        egui::pos2(
                            rect.center().x,
                            rect.top() + 10.0 + tokens::metric::TILE_ICON / 2.0,
                        ),
                        egui::Vec2::splat(tokens::metric::TILE_ICON),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(icon_rect)
                            .layout(Layout::centered_and_justified(
                                egui::Direction::LeftToRight,
                            )),
                    );
                    let label = icons.type_label(&entry.name, entry.is_dir);
                    icons.show_sized(
                        &mut child,
                        &entry.name,
                        entry.is_dir,
                        &label,
                        tokens::metric::TILE_ICON,
                    );

                    // Two lines of name under the icon; anything longer is
                    // clipped by the tile instead of stretching it.
                    let text_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + 6.0, icon_rect.bottom() + 6.0),
                        egui::pos2(rect.right() - 6.0, rect.bottom() - 4.0),
                    );
                    let mut text_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(text_rect)
                            .layout(Layout::top_down(Align::Center)),
                    );
                    text_ui.set_clip_rect(text_rect);
                    text_ui.add(
                        egui::Label::new(
                            RichText::new(&entry.name)
                                .size(tokens::font::CAPTION)
                                .color(if selected { p.accent } else { p.text }),
                        )
                        .wrap()
                        .selectable(false),
                    );

                    if resp.clicked() {
                        // Ctrl on Windows/Linux, Cmd on macOS.
                        clicked_row = Some((entry.path.clone(), mods.command, mods.shift));
                    }
                    // Right-clicking a selected tile keeps the whole
                    // selection, so the menu acts on all of it.
                    if resp.secondary_clicked() && !selected {
                        clicked_row = Some((entry.path.clone(), false, false));
                    }
                    if resp.clicked() {
                        let now = std::time::Instant::now();
                        if let Some((path, at)) = &last_click
                            && path == &entry.path
                            && now.duration_since(*at) < std::time::Duration::from_millis(400)
                        {
                            opened = Some(entry.clone());
                            last_click = None;
                        } else {
                            last_click = Some((entry.path.clone(), now));
                        }
                    }
                    resp.context_menu(|ui| {
                        let t = i18n::t();
                        if ui.button(t.open).clicked() {
                            opened = Some(entry.clone());
                            ui.close();
                        }
                        // Same as the list view: download follows the
                        // selection.
                        let selected_count = selection.len();
                        let download_label = if selected_count > 1 {
                            t.download_n(selected_count)
                        } else if entry.is_dir {
                            t.download_zip.into()
                        } else {
                            t.download.into()
                        };
                        if ui.button(download_label).clicked() {
                            download_selection = true;
                            ui.close();
                        }
                        if ui
                            .add_enabled(can_delete, egui::Button::new(t.delete))
                            .clicked()
                        {
                            delete_selected = true;
                            ui.close();
                        }
                        if ui
                            .add_enabled(can_move, egui::Button::new(t.move_rename))
                            .clicked()
                        {
                            move_selection = true;
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(t.copy_link).clicked() {
                            copy_link = Some((entry.path.clone(), entry.is_dir));
                            ui.close();
                        }
                    });
                }
                });
                ui.add_space(GAP);
            }
        });

    app.ui.last_click = last_click;
    if let Some((path, ctrl, shift)) = clicked_row
        && let Some(state) = app.servers.get_mut(app.active)
    {
        state.click_row(&path, ctrl, shift);
    }
    if let Some(entry) = opened {
        open_entry(app, &entry);
    }
    if download_selection {
        let selected = app.selected_entries();
        app.download_selection(&selected);
    }
    if delete_selected {
        app.dialogs = Dialogs::ConfirmDelete {
            paths: app
                .servers
                .get(app.active)
                .map(|s| s.selection.iter().cloned().collect())
                .unwrap_or_default(),
        };
    }
    if let Some((path, is_dir)) = copy_link {
        // A link rather than a path: the same URL the client requests, so it
        // can be pasted into a browser or a chat message unchanged.
        let url = app
            .servers
            .get(app.active)
            .map(|server| server.config.link_for(&path, is_dir));
        if let Some(url) = url {
            ui.ctx().copy_text(url.clone());
            app.set_status(i18n::t().copied_link(&url), false);
        }
    }
    if move_selection {
        app.open_move_dialog();
    }
    tiles
}

/// Pair each selected entry with the local path it downloads to.
///
/// Files keep their names; folders get a `.zip` because the server archives
/// them. Separated from [`App::download_selection`] so the naming rules are
/// testable without opening a folder picker.
fn open_entry(app: &mut App, entry: &Entry) {
    if entry.is_dir {
        app.navigate(entry.path.clone(), true);
        if let Some(state) = app.servers.get_mut(app.active) {
            state.select_only(entry.path.clone());
        }
    } else {
        // Double-click a file: fetch it and hand it to the OS, like a file
        // manager. The "下载" context-menu item still uses the download dir.
        app.open_file(entry);
        app.set_status(i18n::t().opening(&entry.name), false);
    }
}

fn search_table(app: &mut App, ui: &mut Ui, hits: &[SearchHit]) {
    let t = i18n::t();
    let mut opened: Option<Entry> = None;
    let mut download: Option<Entry> = None;
    let p = theme::palette(ui.ctx());
    TableBuilder::new(ui)
        .striped(false)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().at_least(200.0).clip(true))
        .column(Column::initial(90.0))
        .column(Column::initial(120.0))
        .min_scrolled_height(0.0)
        .header(tokens::metric::HEADER_H, |mut header| {
            header.col(|ui| {
                ui.label(
                    RichText::new(t.search_results)
                        .size(tokens::font::CAPTION)
                        .color(p.text_faint),
                );
            });
            header.col(|ui| {
                ui.label(
                    RichText::new(t.col_type)
                        .size(tokens::font::CAPTION)
                        .color(p.text_faint),
                );
            });
            header.col(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(t.col_size)
                            .size(tokens::font::CAPTION)
                            .color(p.text_faint),
                    );
                });
            });
        })
        .body(|body| {
            body.rows(tokens::metric::ROW_H, hits.len(), |mut row| {
                let hit = &hits[row.index()];
                row.col(|ui| {
                    let resp = ui.add(
                        egui::Label::new(format!(
                            "{} {}",
                            if hit.entry.is_dir {
                                theme::dir_icon()
                            } else {
                                theme::file_icon(&hit.entry.name)
                            },
                            hit.rel
                        ))
                        .sense(Sense::click())
                        .truncate(),
                    );
                    if resp.double_clicked() {
                        opened = Some(hit.entry.clone());
                    }
                    resp.context_menu(|ui| {
                        if ui.button(t.open_containing_dir).clicked() {
                            opened = Some(hit.entry.clone());
                            ui.close();
                        }
                        if ui.button(t.download).clicked() {
                            download = Some(hit.entry.clone());
                            ui.close();
                        }
                    });
                });
                row.col(|ui| {
                    ui.label(if hit.entry.is_dir { t.folder } else { t.file });
                });
                row.col(|ui| {
                    if hit.entry.is_dir {
                        ui.label(
                            RichText::new("—")
                                .size(tokens::font::MONO)
                                .color(p.text_faint),
                        );
                    } else {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(theme::format_size(hit.entry.size))
                                    .monospace()
                                    .size(tokens::font::MONO)
                                    .color(p.text_muted),
                            );
                        });
                    }
                });
            });
        });
    if let Some(entry) = opened {
        if entry.is_dir {
            app.navigate(entry.path, true);
        } else if let Some(parent) = entry.path.parent() {
            app.navigate(parent, true);
        }
    }
    if let Some(entry) = download {
        app.start_download(&entry);
    }
}
