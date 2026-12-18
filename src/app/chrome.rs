//! The chrome around the file list: server picker, navigation, address bar,
//! search box, status bar and the transfer queue.

use eframe::egui;
use egui::{Align, Key, Layout, RichText, Sense, TextEdit, Ui};

use crate::i18n;
use crate::remote_path::RemotePath;
use crate::state::ConnStatus;
use crate::theme::tokens;
use crate::worker::Cmd;
use crate::theme;

use super::{App, Dialogs, ServerForm, TransferKind, TransferState};
/// Horizontal padding inside an input-like field.
const FIELD_PAD_X: f32 = 10.0;

pub(super) fn top_bar(app: &mut App, ui: &mut Ui) {
    let p = theme::palette(ui.ctx());
    let frame = egui::Frame::NONE
        .fill(p.bg_panel)
        .inner_margin(egui::Margin::symmetric(12, 0))
        .stroke(egui::Stroke::new(1.0, p.border));
    egui::Panel::top("toolbar")
        .frame(frame)
        .show(ui, |ui| {
        // A horizontal row costs `item_spacing.y` even inside a fixed-height
        // bar; zero it so the padding below is not silently doubled.
        ui.spacing_mut().item_spacing.y = 0.0;
        // The frame's 1px stroke is part of the 48pt bar.
        let pad = (tokens::metric::TOOLBAR_H - tokens::metric::CONTROL_H) / 2.0 - 1.0;
        ui.add_space(pad);
        ui.horizontal(|ui| {
            // Right-to-left layout occupies all remaining width, so the right
            // cluster goes first; the left cluster is nested inside it and
            // fills what is left. Doing it the other way round pushes the
            // left controls out of the panel entirely.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                use crate::theme::icons::icon_button;
                let t = i18n::t();
                if icon_button(ui, crate::theme::icons::Icon::Settings, true, t.settings).clicked()
                {
                    app.ui.show_settings = true;
                }
                search_box(app, ui);

                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    server_switcher(app, ui);
                    ui.add_space(10.0);
                    nav_buttons(app, ui);
                    ui.add_space(10.0);
                    address_bar(app, ui);
                });
            });
        });
        ui.add_space(pad);
    });
}

fn server_switcher(app: &mut App, ui: &mut Ui) {
    let t = i18n::t();
    let current = app
        .servers
        .get(app.active)
        .map(|s| (s.config.display_name(), s.status))
        .unwrap_or_else(|| (t.no_server.into(), ConnStatus::Disconnected));

    // Give the combo the same field look as the address and search boxes, so
    // the three controls read as one family instead of three widgets.
    let p = theme::palette(ui.ctx());
    ui.scope(|ui| {
        let widgets = &mut ui.style_mut().visuals.widgets;
        for v in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.open] {
            v.bg_fill = p.bg_sunken;
            v.weak_bg_fill = p.bg_sunken;
            v.bg_stroke = egui::Stroke::new(1.0, p.border);
            v.corner_radius = egui::CornerRadius::same(tokens::radius::CONTROL);
            v.fg_stroke = egui::Stroke::new(1.0, p.text);
        }
        egui::ComboBox::from_id_salt("server-switcher")
            .selected_text(
                RichText::new(server_label(&current.0, current.1))
                    .size(tokens::font::BODY)
                    .color(p.text),
            )
            .width(170.0)
            .show_ui(ui, |ui| {
            let mut pick: Option<usize> = None;
            for (i, server) in app.servers.iter().enumerate() {
                let label = server_label(&server.config.display_name(), server.status);
                if ui.selectable_label(i == app.active, label).clicked() {
                    pick = Some(i);
                }
            }
            ui.separator();
            if ui.button(t.add_server_dots).clicked() {
                app.dialogs = Dialogs::AddServer(ServerForm::default());
            }
            if !app.servers.is_empty()
                && ui.button(t.edit_current_server).clicked()
                && let Some(server) = app.servers.get(app.active)
            {
                app.dialogs = Dialogs::EditServer(ServerForm::from_config(
                    app.active,
                    &server.config,
                ));
            }
            if let Some(i) = pick {
                app.active = i;
                app.ui.address = app
                    .servers
                    .get(i)
                    .map(|s| s.cwd.to_string())
                    .unwrap_or_default();
                if app.servers.get(i).is_some_and(|s| s.status == ConnStatus::Disconnected) {
                    app.connect(i);
                } else if app.servers.get(i).is_some_and(|s| s.is_ready()) {
                    app.request_listing(i);
                }
            }
        });
    });
}

pub(super) fn server_label(name: &str, status: ConnStatus) -> String {
    let dot = match status {
        ConnStatus::Ready => "● ",
        ConnStatus::Connecting => "◐ ",
        ConnStatus::Failed => "○ ",
        ConnStatus::Disconnected => "○ ",
    };
    format!("{dot}{name}")
}

fn nav_buttons(app: &mut App, ui: &mut Ui) {
    use crate::theme::icons::{icon_button, Icon};
    let t = i18n::t();

    let (can_back, can_forward) = app
        .servers
        .get(app.active)
        .map(|s| (s.history_idx > 0, s.history_idx + 1 < s.history.len()))
        .unwrap_or((false, false));

    // Back/forward only step the history cursor; the server still has to be
    // told to show that path. `navigate(path, false)` does exactly that
    // without pushing a duplicate history entry.
    if icon_button(ui, Icon::ChevronLeft, can_back, t.back).clicked()
        && let Some(server) = app.servers.get_mut(app.active)
        && let Some(path) = server.go_back()
    {
        app.navigate(path, false);
    }
    if icon_button(ui, Icon::ChevronRight, can_forward, t.forward).clicked()
        && let Some(server) = app.servers.get_mut(app.active)
        && let Some(path) = server.go_forward()
    {
        app.navigate(path, false);
    }
    if icon_button(ui, Icon::Refresh, true, t.refresh_f5).clicked() {
        app.refresh_current();
    }
}

/// A recessed, input-like surface. The address bar and the search box share
/// it so the toolbar has one field style rather than two.
fn field(ui: &mut Ui, width: f32, add_contents: impl FnOnce(&mut Ui)) {
    let p = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(width, tokens::metric::CONTROL_H),
        Sense::hover(),
    );
    ui.painter().rect(
        rect,
        egui::CornerRadius::same(tokens::radius::CONTROL),
        p.bg_sunken,
        egui::Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink2(egui::vec2(FIELD_PAD_X, 1.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.set_clip_rect(inner);
    // A text edit otherwise takes `interact_size.y` (30) for its own box and
    // draws the hint/caret at the top of it, which makes the text sit high in
    // the field. A one-line field only needs the text's own height; the row
    // then centres that box.
    child.spacing_mut().interact_size.y = 18.0;
    add_contents(&mut child);
}

pub(super) fn address_bar(app: &mut App, ui: &mut Ui) {
    // The right cluster has already been laid out, so only the truly
    // remaining width is available here.
    let width = ui.available_width().max(120.0);
    let p = theme::palette(ui.ctx());
    let t = i18n::t();
    if !app.ui.address_editing {
        // Breadcrumb: click a crumb to jump.
        let crumbs: Vec<(RemotePath, String)> = app
            .servers
            .get(app.active)
            .map(|s| {
                let mut out = vec![(RemotePath::root(), s.config.display_name())];
                out.extend(s.cwd.breadcrumbs().map(|(p, n)| (p, n.to_owned())));
                out
            })
            .unwrap_or_default();
        field(ui, width, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let mut jump: Option<RemotePath> = None;
            for (i, (path, name)) in crumbs.iter().enumerate() {
                if i > 0 {
                    ui.label(
                        RichText::new("/")
                            .size(tokens::font::BODY)
                            .color(p.text_faint),
                    );
                }
                // The current folder is the anchor of the path; its ancestors
                // stay quiet so the eye lands on where the user is.
                let current = i + 1 == crumbs.len();
                let mut text = RichText::new(name)
                    .size(tokens::font::BODY)
                    .color(if current { p.text } else { p.text_muted });
                if current {
                    // The folder the user is in carries the emphasis; its
                    // ancestors stay quiet.
                    text = text.strong();
                }
                let resp = ui.add(
                    egui::Label::new(text)
                    .sense(Sense::click())
                    .truncate(),
                );
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    jump = Some(path.clone());
                }
            }
            // A click on the leftover space starts editing, like Explorer.
            let rest = ui.available_width();
            if rest > 4.0 {
                let resp = ui.allocate_response(egui::vec2(rest, 18.0), Sense::click());
                if resp.clicked() {
                    app.ui.address_editing = true;
                    app.ui.address_focus = true;
                    app.ui.address = format!(
                        "/{}",
                        crumbs
                            .iter()
                            .skip(1)
                            .map(|(_, n)| n.as_str())
                            .collect::<Vec<_>>()
                            .join("/")
                    );
                }
            }
            if let Some(path) = jump {
                app.navigate(path, true);
            }
        });
    } else {
        field(ui, width, |ui| {
            let resp = ui.add(
                TextEdit::singleline(&mut app.ui.address)
                    .frame(egui::Frame::NONE)
                    // Symmetric vertical padding: the text edit draws its
                    // glyphs at the top of its own box, so an equal top and
                    // bottom margin is what actually centres the text once the
                    // row centres the box.
                    .margin(egui::Margin::symmetric(0, 4))
                    .desired_width(ui.available_width())
                    .hint_text(t.address_hint),
            );
            // Focus is claimed once, when the editor opens. Afterwards, losing
            // focus (clicking another field) ends editing instead of being
            // undone by a fresh `request_focus` next frame.
            if app.ui.address_focus {
                resp.request_focus();
                app.ui.address_focus = false;
            }
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if enter {
                let text = app.ui.address.trim().to_owned();
                app.ui.address_editing = false;
                if !text.is_empty() {
                    app.navigate(RemotePath::parse(&text), true);
                }
            } else if resp.lost_focus() {
                // Clicked elsewhere: drop the edit without navigating.
                app.ui.address_editing = false;
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                app.ui.address_editing = false;
            }
        });
    }
}

fn search_box(app: &mut App, ui: &mut Ui) {
    let t = i18n::t();
    let ready = app.active_state().is_some_and(|s| s.is_ready());
    let enabled = ready && app.active_state().is_some_and(|s| s.allow_search);
    let p = theme::palette(ui.ctx());
        field(ui, tokens::metric::SEARCH_W, |ui| {
        // A painted magnifier instead of an emoji, so it matches the toolbar.
        let (icon_rect, _) = ui.allocate_exact_size(egui::Vec2::splat(14.0), Sense::hover());
        crate::theme::icons::paint(
            ui.painter(),
            crate::theme::icons::Icon::Search,
            icon_rect,
            p.text_faint,
            p.bg_sunken,
        );
        ui.add_space(2.0);
        // `add_enabled` rather than `add_enabled_ui`: the latter nests a
        // top-down child layout, which left the field's text pinned to the
        // top of the box instead of centred in it.
        let resp = ui.add_enabled(
            enabled,
            TextEdit::singleline(&mut app.ui.search_input)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(0, 4))
                .desired_width(ui.available_width() - 22.0)
                .hint_text(if enabled {
                    t.search_hint
                } else {
                    t.search_disabled
                }),
        );
        if enabled && resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let query = app.ui.search_input.trim().to_owned();
            if !query.is_empty()
                && let Some(server) = app.servers.get_mut(app.active)
            {
                let req = server.search_req.wrapping_add(1);
                server.search_req = req;
                server.search_loading = true;
                let path = server.cwd.clone();
                app.worker.send(Cmd::Search {
                    server: app.active,
                    req,
                    path,
                    query,
                });
            }
        }
        if enabled && !app.ui.search_input.is_empty() {
            let (rect, resp) = ui.allocate_exact_size(egui::Vec2::splat(18.0), Sense::click());
            if resp.hovered() {
                ui.painter()
                    .rect_filled(rect, egui::CornerRadius::same(4), p.bg_hover);
            }
            crate::theme::icons::paint(
                ui.painter(),
                crate::theme::icons::Icon::Close,
                rect.shrink(4.0),
                if resp.hovered() { p.text } else { p.text_faint },
                p.bg_sunken,
            );
            if resp.on_hover_text(t.clear_search).clicked() {
                app.ui.search_input.clear();
                if let Some(server) = app.servers.get_mut(app.active) {
                    server.search_results = None;
                }
            }
        }
        });
}

pub(super) fn status_bar(app: &mut App, ui: &mut Ui) {
    let t = i18n::t();
    let p = theme::palette(ui.ctx());
    let small = |text: String, color: egui::Color32| {
        RichText::new(text).size(tokens::font::CAPTION).color(color)
    };
    egui::Panel::bottom("status")
        .frame(
            egui::Frame::NONE
                .fill(p.bg_panel)
                .inner_margin(egui::Margin::symmetric(12, 0))
                .stroke(egui::Stroke::new(1.0, p.border)),
        )
        .show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // The global 30pt interact height would make this one-line bar ~40pt
        // tall; a status bar only needs room for 12pt text (and a small
        // button).
        ui.spacing_mut().interact_size.y = 18.0;
        // The frame's stroke counts toward the status bar height.
        let pad = (tokens::metric::STATUS_H - 17.0) / 2.0 - 1.0;
        ui.add_space(pad);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if let Some(server) = app.servers.get(app.active) {
                match server.status {
                    ConnStatus::Ready => {
                        let total = if let Some(hits) = &server.search_results {
                            hits.len()
                        } else {
                            server.entries.len()
                        };
                        let selected = server.selection.len();
                        ui.label(small(t.items(total), p.text_muted));
                        if selected > 0 {
                            ui.label(small("·".into(), p.text_faint));
                            ui.label(small(t.selected(selected), p.accent));
                        }
                    }
                    ConnStatus::Connecting => {
                        ui.spinner();
                        ui.label(small(t.connecting.into(), p.text_muted));
                    }
                    ConnStatus::Failed => {
                        let msg = server.error.clone().unwrap_or_default();
                        ui.label(small(t.connect_failed(&msg), p.danger));
                        if ui
                            .add(
                                egui::Button::new(small(t.retry.into(), p.text))
                                    .frame(false),
                            )
                            .clicked()
                        {
                            app.connect(app.active);
                        }
                    }
                    ConnStatus::Disconnected => {
                        ui.label(small(t.disconnected.into(), p.text_muted));
                    }
                }
            } else {
                ui.label(small(t.add_server_first.into(), p.text_muted));
            }
            // A completed "save as" gets its own hint, independent of the
            // transient status message: it stays until dismissed so the user
            // can always find out where the file went.
            if let Some(path) = app.ui.saved_file.clone() {
                if app.ui.status.is_none() {
                    ui.label(small("·".into(), p.text_faint));
                }
                // Long paths ellipsise instead of stretching the bar.
                ui.add(
                    egui::Label::new(small(
                        t.saved_to(&path.display().to_string()),
                        p.text_muted,
                    ))
                        .truncate()
                        .selectable(false),
                )
                .on_hover_text(path.display().to_string());
                if ui
                    .add(
                        egui::Button::new(small(t.open_containing_folder.into(), p.accent))
                            .frame(false),
                    )
                    .on_hover_text(t.reveal_hint)
                    .clicked()
                {
                    // Pass the file itself so the file manager can select it.
                    if let Err(e) = crate::shell::reveal_in_folder(&path) {
                        app.set_status(t.cant_open_folder(&e.to_string()), true);
                    }
                }
                if ui
                    .add(egui::Button::new(small("✕".into(), p.text_faint)).frame(false))
                    .clicked()
                {
                    app.ui.saved_file = None;
                }
            } else if let Some((msg, is_err)) = app.ui.status.clone() {
                if is_err {
                    ui.label(small(msg, p.danger));
                } else {
                    ui.add(
                        egui::Label::new(small(msg, p.text_muted))
                            .truncate()
                            .selectable(false),
                    );
                }
                if ui
                    .add(egui::Button::new(small("✕".into(), p.text_faint)).frame(false))
                    .clicked()
                {
                    app.ui.status = None;
                }
            }
            // The right cluster goes last: a right-to-left layout claims all
            // the width that is left, so as the final widget it lands on the
            // right edge without pushing the status text off-screen.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Live progress for running transfers. A transient message
                // (e.g. the "uploaded" note) takes precedence, so this only
                // appears while something is actually moving.
                if app.ui.status.is_none() && app.ui.saved_file.is_none() {
                    running_transfer(app, ui);
                }
                if let Some(server) = app.servers.get(app.active) {
                    if server.status == ConnStatus::Ready {
                        if let Some(user) = &server.user {
                            ui.label(small(t.user(user), p.text_faint));
                        } else if server.auth_required {
                            // Connected without credentials to a server that
                            // wants them: say so rather than silently showing
                            // an anonymous session.
                            ui.label(small(t.anonymous.into(), p.warn));
                        } else {
                            // With nothing else to say on the right, the
                            // server address both fills the bar and answers
                            // "which host am I looking at?".
                            ui.label(small(server.config.api_base(), p.text_faint));
                        }
                    }
                }
            });
        });
        ui.add_space(pad);
    });
}

/// Progress of the first running transfer, shown compactly in the status
/// bar. The full queue lives in the transfers panel; this is the at-a-glance
/// view while the panel is collapsed or has scrolled away.
pub(super) fn running_transfer(app: &mut App, ui: &mut Ui) {
    let t = i18n::t();
    let Some(active) = app
        .transfers
        .iter()
        .position(|x| x.state == TransferState::Running)
    else {
        return;
    };
    let (id, kind, name, done, total) = {
        let x = &app.transfers[active];
        (x.id, x.kind, x.name.clone(), x.done, x.total)
    };
    let others = app
        .transfers
        .iter()
        .filter(|x| x.state == TransferState::Running)
        .count()
        .saturating_sub(1);

    let p = theme::palette(ui.ctx());
    let arrow = if kind == TransferKind::Upload {
        "↑"
    } else {
        "↓"
    };
    let verb = if kind == TransferKind::Upload {
        t.uploading
    } else {
        t.downloading
    };
    ui.label(
        RichText::new(format!("{arrow} {verb} {name}"))
            .size(tokens::font::CAPTION)
            .color(p.text_muted),
    )
        .on_hover_text(format!(
            "{name}: {} / {}",
            theme::format_size(done),
            total.map(theme::format_size).unwrap_or_else(|| "?".into())
        ));
    match total.filter(|total| *total > 0) {
        Some(total) => {
            let frac = done as f32 / total as f32;
            ui.add(
                egui::ProgressBar::new(frac)
                    .desired_width(90.0)
                    .desired_height(6.0)
                    .show_percentage(),
            );
        }
        // Size unknown until the server replies: a spinner plus the running
        // byte count says "something is happening" without inventing a bar.
        None => {
            ui.spinner();
            ui.label(theme::format_size(done));
        }
    }
    if others > 0 {
        ui.label(
            RichText::new(t.more_transfers(others))
                .size(tokens::font::CAPTION)
                .color(p.text_faint),
        );
    }
    if ui
        .add(
            egui::Button::new(
                RichText::new("✕")
                    .size(tokens::font::CAPTION)
                    .color(p.text_faint),
            )
            .frame(false),
        )
        .on_hover_text(t.cancel_hint)
        .clicked()
    {
        app.worker.send(Cmd::Cancel { id });
    }
}

pub(super) fn bottom_bar(app: &mut App, ui: &mut Ui) {
    if app.transfers.is_empty() {
        return;
    }
    // `t` is taken by the loop below (one transfer); the strings are `text`.
    let text = i18n::t();
    let p = theme::palette(ui.ctx());
    egui::Panel::bottom("transfers")
        .frame(
            egui::Frame::NONE
                .fill(p.bg_panel)
                .inner_margin(egui::Margin::symmetric(12, 0))
                .stroke(egui::Stroke::new(1.0, p.border)),
        )
        .show(ui, |ui| {
        ui.add_space(4.0);
        let mut clear_done = false;
        for t in &app.transfers {
            ui.horizontal(|ui| {
                let icon = if t.kind == TransferKind::Upload { "↑" } else { "↓" };
                ui.label(icon);
                ui.label(&t.name);
                // Show which server a transfer belongs to once more than one
                // is connected, since the queue is shared.
                if app.servers.len() > 1 {
                    let label = app
                        .servers
                        .get(t.server)
                        .map(|s| s.config.display_name())
                        .unwrap_or_default();
                    ui.label(RichText::new(label).weak());
                }
                match &t.state {
                    TransferState::Running => {
                        if let Some(total) = t.total.filter(|t| *t > 0) {
                            let frac = t.done as f32 / total as f32;
                            ui.add(
                                egui::ProgressBar::new(frac)
                                    .desired_width(220.0)
                                    .show_percentage(),
                            );
                            ui.label(format!(
                                "{} / {}",
                                theme::format_size(t.done),
                                theme::format_size(total)
                            ));
                        } else {
                            ui.spinner();
                            ui.label(theme::format_size(t.done));
                        }
                        if ui.small_button("✕").on_hover_text(text.cancel_hint).clicked() {
                            app.worker.send(Cmd::Cancel { id: t.id });
                        }
                    }
                    TransferState::Done => {
                        ui.label(
                            RichText::new(text.done)
                                .size(tokens::font::CAPTION)
                                .color(p.success),
                        );
                        clear_done = true;
                    }
                    TransferState::Failed(msg) => {
                        ui.label(
                            RichText::new(text.failed(msg))
                                .size(tokens::font::CAPTION)
                                .color(p.danger),
                        );
                    }
                }
            });
        }
        if clear_done {
            // Keep failures, drop successes once shown.
            app.transfers
                .retain(|t| !matches!(t.state, TransferState::Done));
        }
    });
}
