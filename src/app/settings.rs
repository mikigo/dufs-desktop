//! The settings window and the modal dialogs.

use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{Align, Key, Layout, RichText, TextEdit, Ui};

use crate::api::Credentials;
use crate::config::ServerConfig;
use crate::i18n::{self, Lang};
use crate::secrets;
use crate::state::{ConnStatus, ServerState};
use crate::theme;
use crate::theme::tokens;
use crate::worker::Cmd;

use super::{App, Dialogs, ServerForm, SettingsTab, ViewMode, resolve_move_target};
pub(super) fn settings_window(app: &mut App, ctx: &egui::Context) {
    if !app.ui.show_settings {
        return;
    }
    let mut open = true;
    // A stable id, not the title: egui defaults the window id to its title
    // text, so switching language would look like a brand-new window and the
    // remembered position would be dropped — the window jumped sideways.
    egui::Window::new(i18n::t().settings_title)
        .id(egui::Id::unique("settings-window"))
        .open(&mut open)
        .resizable(false)
        .collapsible(false)
        // Centre the sheet on the main window. Anchoring (instead of
        // `default_pos`) also re-centres it when the app window is resized;
        // the trade-off is that the sheet can no longer be dragged, which is
        // fine for a settings dialog with a close button.
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .default_width(tokens::metric::SETTINGS_W)
        .min_width(tokens::metric::SETTINGS_W)
        // Anchor positioning uses the area's previous size; on the very first
        // frame that is egui's 720x400 default and the sheet would pop off to
        // one side for a frame. Seeding the default with the sheet's real
        // outer size (fixed body height) makes the first frame land centred.
        // Keep this after `default_width`: the latter overwrites the width.
        .default_size(egui::vec2(
            tokens::metric::SETTINGS_W + 2.0 * tokens::space::LG + 2.0,
            571.0,
        ))
        .show(ctx, |ui| {
            let p = theme::palette(ui.ctx());
            // Pin the width: egui sizes windows to their content otherwise,
            // and the settings body would shrink to the widest label.
            ui.set_width(tokens::metric::SETTINGS_W);
            ui.spacing_mut().item_spacing = egui::vec2(
                crate::theme::tokens::space::SM,
                crate::theme::tokens::space::SM,
            );

            // Fixed body height so switching pages never resizes the window.
            let body_h = tokens::metric::SETTINGS_BODY_H;
            ui.horizontal_top(|ui| {
                // ---- sidebar ----
                egui::Frame::NONE
                    .fill(p.bg_panel)
                    .inner_margin(egui::Margin::symmetric(8, 8))
                    .corner_radius(egui::CornerRadius::same(tokens::radius::CARD))
                    .show(ui, |ui| {
                        ui.set_width(tokens::metric::SETTINGS_SIDEBAR_W);
                        ui.set_height(body_h - 16.0);
                        ui.vertical(|ui| {
                            for tab in SettingsTab::ALL {
                                let selected = app.ui.settings_tab == tab;
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(
                                        ui.available_width(),
                                        tokens::metric::SETTINGS_TAB_H,
                                    ),
                                    egui::Sense::click(),
                                );
                                if selected {
                                    ui.painter().rect_filled(
                                        rect,
                                        egui::CornerRadius::same(tokens::radius::CONTROL),
                                        p.bg_selected,
                                    );
                                    // Accent bar on the left edge.
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(
                                            rect.left_top(),
                                            egui::vec2(2.0, rect.height()),
                                        ),
                                        egui::CornerRadius::same(1),
                                        p.accent,
                                    );
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(
                                        rect,
                                        egui::CornerRadius::same(tokens::radius::CONTROL),
                                        p.bg_hover,
                                    );
                                }
                                ui.painter().text(
                                    egui::pos2(rect.left() + 12.0, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    tab.label(),
                                    egui::FontId::proportional(
                                        crate::theme::tokens::font::BODY,
                                    ),
                                    if selected { p.text } else { p.text_muted },
                                );
                                if resp.clicked() {
                                    app.ui.settings_tab = tab;
                                }
                            }
                        });
                    });

                ui.add_space(crate::theme::tokens::space::MD);

                // ---- content ----
                egui::ScrollArea::vertical()
                    .max_height(body_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let width = ui.available_width();
                        // The scroll area inherits the parent row's horizontal
                        // layout; a vertical wrapper is what makes sections
                        // stack instead of flowing side by side.
                        ui.allocate_ui_with_layout(
                            egui::vec2(width, body_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                        ui.set_width(width);
                        match app.ui.settings_tab {
                            SettingsTab::Appearance => settings_appearance(app, ui, ctx),
                            SettingsTab::Files => settings_files(app, ui),
                            SettingsTab::Servers => settings_servers(app, ui),
                            SettingsTab::About => settings_about(app, ui),
                        }
                            },
                        );
                    });
            });

            ui.add_space(crate::theme::tokens::space::SM);
            ui.separator();
            ui.add_space(crate::theme::tokens::space::XS);
            ui.horizontal(|ui| {
                if app.config_dirty {
                    ui.label(
                        RichText::new(i18n::t().unsaved_changes)
                            .small()
                            .color(p.warn),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let save = ui.add(
                        egui::Button::new(RichText::new(i18n::t().save).color(egui::Color32::WHITE))
                            .fill(p.accent)
                            .corner_radius(egui::CornerRadius::same(tokens::radius::CONTROL))
                            .min_size(egui::vec2(72.0, 28.0)),
                    );
                    if save.clicked() {
                        app.save_settings();
                    }
                    if ui
                        .add(
                            egui::Button::new(i18n::t().close)
                                .min_size(egui::vec2(72.0, 28.0))
                                .corner_radius(egui::CornerRadius::same(tokens::radius::CONTROL)),
                        )
                        .clicked()
                    {
                        app.ui.show_settings = false;
                    }
                });
            });
        });
    if !open {
        app.ui.show_settings = false;
    }
}

/// A group heading plus its explanatory line, stacked vertically.
///
/// Wrapped in `vertical` because the settings body is filled by callers that
/// may already be inside a horizontal layout; without this the heading and
/// the section after it end up side by side.
fn settings_section(ui: &mut egui::Ui, title: &str, hint: &str) {
    ui.vertical(|ui| {
        let p = theme::palette(ui.ctx());
        ui.add_space(crate::theme::tokens::space::XS);
        ui.label(
            RichText::new(title)
                .strong()
                .size(crate::theme::tokens::font::SUBHEAD),
        );
        if !hint.is_empty() {
            ui.label(RichText::new(hint).small().color(p.text_faint));
        }
        ui.add_space(crate::theme::tokens::space::SM);
    });
}

pub(super) fn settings_appearance(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
    let p = theme::palette(ui.ctx());
    let t = i18n::t();

    settings_section(ui, t.settings_language, t.settings_language_hint);
    // A segmented control, the same shape as the theme picker below.
    let options = [(Lang::En, t.language_en), (Lang::Zh, t.language_zh)];
    let cell_w = 96.0;
    let cell_h = 30.0;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(cell_w * options.len() as f32, cell_h),
        egui::Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(tokens::radius::CARD), p.bg_sunken);
    for (i, (value, label)) in options.iter().enumerate() {
        let cell = egui::Rect::from_min_size(
            egui::pos2(rect.left() + i as f32 * cell_w, rect.top()),
            egui::vec2(cell_w, cell_h),
        );
        let resp = ui.interact(
            cell,
            ui.scope_id().with(("lang", value.as_config())),
            egui::Sense::click(),
        );
        let active = app.ui.language == *value;
        if active {
            ui.painter()
                .rect_filled(cell.shrink(2.0), egui::CornerRadius::same(5), p.bg_elevated);
            ui.painter().rect_stroke(
                cell.shrink(2.0),
                egui::CornerRadius::same(5),
                egui::Stroke::new(1.0, p.accent),
                egui::StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(cell.shrink(2.0), egui::CornerRadius::same(5), p.bg_hover);
        }
        ui.painter().text(
            cell.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(crate::theme::tokens::font::BODY),
            if active { p.text } else { p.text_muted },
        );
        if resp.clicked() && !active {
            app.ui.language = *value;
            i18n::set_lang(*value);
            app.config_dirty = true;
        }
    }

    ui.add_space(crate::theme::tokens::space::LG);
    ui.separator();
    ui.add_space(crate::theme::tokens::space::SM);

    settings_section(ui, t.settings_theme, t.settings_theme_hint);

    let options = [
        ("system", t.theme_system),
        ("dark", t.theme_dark),
        ("light", t.theme_light),
    ];
    let cell_w = 96.0;
    let cell_h = 30.0;
    let total_w = cell_w * options.len() as f32;
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(total_w, cell_h), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(tokens::radius::CARD), p.bg_sunken);
    for (i, (value, label)) in options.iter().enumerate() {
        let cell = egui::Rect::from_min_size(
            egui::pos2(rect.left() + i as f32 * cell_w, rect.top()),
            egui::vec2(cell_w, cell_h),
        );
        let resp = ui.interact(cell, ui.scope_id().with(("theme", value)), egui::Sense::click());
        let active = app.ui.theme == *value;
        if active {
            ui.painter().rect_filled(
                cell.shrink(2.0),
                egui::CornerRadius::same(5),
                p.bg_elevated,
            );
            ui.painter().rect_stroke(
                cell.shrink(2.0),
                egui::CornerRadius::same(5),
                egui::Stroke::new(1.0, p.accent),
                egui::StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(
                cell.shrink(2.0),
                egui::CornerRadius::same(5),
                p.bg_hover,
            );
        }
        ui.painter().text(
            cell.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(crate::theme::tokens::font::BODY),
            if active { p.text } else { p.text_muted },
        );
        if resp.clicked() && !active {
            app.ui.theme = (*value).into();
            theme::apply_theme(ctx, value);
            app.config_dirty = true;
        }
    }

    ui.add_space(crate::theme::tokens::space::LG);
    ui.separator();
    ui.add_space(crate::theme::tokens::space::SM);

    settings_section(ui, t.settings_view, t.settings_view_hint);
    ui.horizontal(|ui| {
        for (mode, label) in [(ViewMode::List, t.view_list), (ViewMode::Icons, t.view_icons)] {
            let active = app.ui.view_mode == mode;
            if ui
                .add(
                    egui::Button::new(label)
                        .min_size(egui::vec2(80.0, 26.0))
                        .corner_radius(egui::CornerRadius::same(tokens::radius::CONTROL))
                        .fill(if active { p.bg_selected } else { p.bg_sunken }),
                )
                .clicked()
            {
                app.set_view_mode(mode);
            }
        }
    });
}

fn settings_files(app: &mut App, ui: &mut egui::Ui) {
    let p = theme::palette(ui.ctx());
    let t = i18n::t();
    settings_section(ui, t.temp_dir, t.temp_dir_hint);

    ui.add_space(crate::theme::tokens::space::XS);
    ui.horizontal(|ui| {
        let avail = ui.available_width() - 96.0;
        ui.add(
            TextEdit::singleline(&mut app.config.temp_dir)
                .desired_width(avail.max(200.0))
                .hint_text(t.temp_dir_placeholder(
                    &crate::config::default_temp_dir().display().to_string(),
                )),
        );
        if ui
            .add(egui::Button::new(t.browse).min_size(egui::vec2(72.0, 26.0)))
            .clicked()
            && let Some(dir) = rfd::FileDialog::new()
                .set_directory(app.config.temp_dir())
                .pick_folder()
        {
            app.config.temp_dir = dir.display().to_string();
            app.config_dirty = true;
        }
    });
    ui.add_space(crate::theme::tokens::space::XS);
    ui.label(
        RichText::new(t.currently_using(&app.config.temp_dir().display().to_string()))
            .small()
            .color(p.text_faint),
    );

    ui.add_space(crate::theme::tokens::space::MD);

    // Automatic cleanup of the staging directory. Both controls edit the
    // config in place; "立即清理" applies the current values right away so
    // the user can see the effect without restarting.
    let mut cleanup_changed = false;
    if crate::theme::icons::checkbox(
        ui,
        &mut app.config.temp_cleanup.enabled,
        t.auto_cleanup,
    )
    .clicked()
    {
        cleanup_changed = true;
    }
    ui.add_space(crate::theme::tokens::space::XS);
    ui.horizontal(|ui| {
        let enabled = app.config.temp_cleanup.enabled;
        ui.add_enabled_ui(enabled, |ui| {
            ui.label(t.delete_older_than);
            let mut days = app.config.temp_cleanup.days;
            let resp = ui.add(
                egui::DragValue::new(&mut days)
                    .range(1..=3650)
                    .speed(0.2)
                    .suffix(t.days),
            );
            if resp.changed() {
                app.config.temp_cleanup.days = days.clamp(1, 3650);
                cleanup_changed = true;
            }
            if !t.delete_older_than_after.is_empty() {
                ui.label(t.delete_older_than_after);
            }
        });
        ui.add_space(crate::theme::tokens::space::SM);
        if ui
            .add_enabled(
                enabled,
                egui::Button::new(t.clean_now).min_size(egui::vec2(80.0, 26.0)),
            )
            .on_hover_text(t.clean_now_hint)
            .clicked()
        {
            app.run_staging_cleanup();
        }
    });
    if cleanup_changed {
        app.config_dirty = true;
    }
    ui.add_space(crate::theme::tokens::space::XS);
    ui.label(
        RichText::new(t.cleanup_scope)
            .small()
            .color(p.text_faint),
    );

    ui.add_space(crate::theme::tokens::space::LG);

    settings_section(ui, t.download_dir, t.download_dir_hint);
    if let Some(server) = app.servers.get(app.active) {
        ui.label(
            RichText::new(server.config.download_dir.display().to_string())
                .small()
                .color(p.text_muted),
        );
    }
}

fn settings_servers(app: &mut App, ui: &mut egui::Ui) {
    let p = theme::palette(ui.ctx());
    let dark = ui.visuals().dark_mode;
    let t = i18n::t();
    settings_section(ui, t.tab_servers, t.servers_section_hint);

    if app.servers.is_empty() {
        ui.label(RichText::new(t.no_servers_yet).color(p.text_faint));
        ui.add_space(crate::theme::tokens::space::SM);
    }

    let mut pick: Option<usize> = None;
    let mut edit: Option<usize> = None;
    let mut delete: Option<usize> = None;

    for (i, server) in app.servers.iter().enumerate() {
        let active = i == app.active;
        let (rect, resp) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 58.0),
            egui::Sense::click(),
        );
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(tokens::radius::CARD),
            if active {
                p.bg_selected
            } else if resp.hovered() {
                p.bg_hover
            } else {
                p.bg_panel
            },
        );
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(tokens::radius::CARD),
            egui::Stroke::new(1.0, if active { p.accent } else { p.line(dark) }),
            egui::StrokeKind::Inside,
        );

        let dot = egui::pos2(rect.left() + 14.0, rect.top() + 20.0);
        let dot_color = match server.status {
            ConnStatus::Ready => p.success,
            ConnStatus::Connecting => p.warn,
            ConnStatus::Failed => p.danger,
            ConnStatus::Disconnected => p.text_faint,
        };
        ui.painter().circle_filled(dot, 3.5, dot_color);

        ui.painter().text(
            egui::pos2(rect.left() + 26.0, rect.top() + 20.0),
            egui::Align2::LEFT_CENTER,
            server.config.display_name(),
            egui::FontId::proportional(crate::theme::tokens::font::BODY),
            p.text,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 14.0, rect.top() + 40.0),
            egui::Align2::LEFT_CENTER,
            server.config.api_base(),
            egui::FontId::proportional(crate::theme::tokens::font::CAPTION),
            p.text_muted,
        );
        let badge = if server.allow_upload { t.writable } else { t.readonly };
        ui.painter().text(
            egui::pos2(rect.right() - 110.0, rect.top() + 40.0),
            egui::Align2::RIGHT_CENTER,
            badge,
            egui::FontId::proportional(crate::theme::tokens::font::CAPTION),
            if server.allow_upload { p.success } else { p.warn },
        );

        // Action buttons overlaid on the card's top-right corner.
        let edit_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 44.0, rect.top() + 20.0),
            egui::vec2(40.0, 20.0),
        );
        let del_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 84.0, rect.top() + 20.0),
            egui::vec2(40.0, 20.0),
        );
        let edit_resp =
            ui.interact(edit_rect, ui.scope_id().with(("edit-server", i)), egui::Sense::click());
        let del_resp =
            ui.interact(del_rect, ui.scope_id().with(("del-server", i)), egui::Sense::click());
        ui.painter().text(
            edit_resp.rect.center(),
            egui::Align2::CENTER_CENTER,
            t.edit,
            egui::FontId::proportional(crate::theme::tokens::font::CAPTION),
            if edit_resp.hovered() { p.accent } else { p.text_muted },
        );
        ui.painter().text(
            del_resp.rect.center(),
            egui::Align2::CENTER_CENTER,
            t.delete,
            egui::FontId::proportional(crate::theme::tokens::font::CAPTION),
            p.danger,
        );

        if resp.clicked() {
            pick = Some(i);
        }
        if edit_resp.clicked() {
            edit = Some(i);
        }
        if del_resp.clicked() {
            delete = Some(i);
        }
        ui.add_space(crate::theme::tokens::space::XS);
    }

    ui.add_space(crate::theme::tokens::space::SM);
    if ui
        .add(
            egui::Button::new(t.add_server_dots)
                .min_size(egui::vec2(120.0, 28.0))
                .corner_radius(egui::CornerRadius::same(tokens::radius::CONTROL))
                .fill(p.bg_sunken),
        )
        .clicked()
    {
        app.dialogs = Dialogs::AddServer(ServerForm::default());
    }

    if let Some(i) = edit {
        app.dialogs = Dialogs::EditServer(ServerForm::from_config(i, &app.servers[i].config));
    }
    if let Some(i) = pick {
        app.active = i;
        if app
            .servers
            .get(i)
            .is_some_and(|s| s.status == ConnStatus::Disconnected)
        {
            app.connect(i);
        }
    }
    if let Some(i) = delete {
        let old_len = app.servers.len();
        let removed = app.servers.remove(i);
        if removed.config.save_password {
            secrets::forget(&removed.config);
        }
        app.config.servers.remove(i);
        // Worker clients are keyed by index; dropping one shifts every later
        // index, so clear the whole pool and reconnect.
        for idx in 0..old_len {
            app.worker.send(Cmd::Disconnect { server: idx });
        }
        app.active = app.active.min(app.servers.len().saturating_sub(1));
        if !app.servers.is_empty() {
            app.connect(app.active);
        }
        app.config_dirty = true;
    }
}

fn settings_about(_app: &mut App, ui: &mut egui::Ui) {
    let p = theme::palette(ui.ctx());
    let t = i18n::t();
    ui.add_space(crate::theme::tokens::space::SM);
    ui.label(
        RichText::new("dufs-desktop")
            .strong()
            .size(crate::theme::tokens::font::TITLE),
    );
    ui.label(
        RichText::new(t.version(env!("CARGO_PKG_VERSION")))
            .small()
            .color(p.text_faint),
    );
    ui.add_space(crate::theme::tokens::space::MD);
    ui.label(t.tagline);
    ui.add_space(crate::theme::tokens::space::MD);

    let path = crate::config::Config::path()
        .map(|p: std::path::PathBuf| p.display().to_string())
        .unwrap_or_else(|| t.config_dir_missing.into());
    ui.label(RichText::new(t.config_file).small().color(p.text_faint));
    ui.label(RichText::new(path).small().color(p.text_muted));
}

/// A dialog's single-line text field, reporting whether Enter was pressed.
///
/// The field claims the focus every frame, which is what makes a dialog
/// usable without clicking into it first. The claim has to happen *after*
/// `lost_focus()` is read: `request_focus()` takes the focus immediately, so
/// reading it afterwards always reports "still focused" and Enter would never
/// submit — which is exactly how renaming silently stopped working.
fn enter_field(ui: &mut Ui, buf: &mut String, hint: &str) -> bool {
    let resp = ui.add(
        TextEdit::singleline(buf)
            .desired_width(f32::INFINITY)
            .hint_text(hint),
    );
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    resp.request_focus();
    enter
}

/// A modal dialog with one shared look: a title, an optional hint line, the
/// caller's body, then a right-aligned Cancel / primary button pair. Every
/// dialog in the app goes through this so padding, type sizes and button
/// colours stay identical.
pub(super) struct DialogFrame<'a> {
    pub(super) id: &'a str,
    pub(super) title: &'a str,
    pub(super) hint: &'a str,
    pub(super) width: f32,
    pub(super) primary: &'a str,
    pub(super) danger: bool,
    /// Optional extra button shown left of Cancel (e.g. "测试连接").
    pub(super) secondary: Option<&'a str>,
}

impl DialogFrame<'_> {
    /// Draw the dialog. Returns `(submit, cancel, secondary)` for the caller
    /// to act on; `secondary` is true only when that button was clicked.
    pub(super) fn show(
        self,
        ctx: &egui::Context,
        body: impl FnOnce(&mut Ui),
    ) -> (bool, bool, bool) {
        let p = theme::palette(ctx);
        let (mut submit, mut cancel, mut secondary) = (false, false, false);
        egui::Modal::new(egui::Id::unique(self.id)).show(ctx, |ui| {
            ui.set_width(self.width);
            ui.label(
                RichText::new(self.title)
                    .strong()
                    .size(crate::theme::tokens::font::SUBHEAD),
            );
            if !self.hint.is_empty() {
                ui.label(RichText::new(self.hint).small().color(p.text_muted));
            }
            ui.add_space(crate::theme::tokens::space::SM);
            body(ui);
            ui.add_space(crate::theme::tokens::space::MD);
            ui.separator();
            ui.add_space(crate::theme::tokens::space::XS);
            ui.horizontal(|ui| {
                // The secondary action sits on the left, away from the
                // destructive/primary pair.
                if let Some(label) = self.secondary
                    && ui
                        .add(
                            egui::Button::new(label).corner_radius(egui::CornerRadius::same(
                                crate::theme::tokens::radius::CONTROL,
                            )),
                        )
                        .clicked()
                {
                    secondary = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let fill = if self.danger { p.danger } else { p.accent };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(self.primary).color(egui::Color32::WHITE),
                            )
                            .fill(fill)
                            .corner_radius(egui::CornerRadius::same(
                                crate::theme::tokens::radius::CONTROL,
                            ))
                            .min_size(egui::vec2(72.0, 28.0)),
                        )
                        .clicked()
                    {
                        submit = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(i18n::t().cancel)
                                .corner_radius(egui::CornerRadius::same(
                                    crate::theme::tokens::radius::CONTROL,
                                ))
                                .min_size(egui::vec2(72.0, 28.0)),
                        )
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        });
        (submit, cancel, secondary)
    }
}

pub(super) fn dialogs(app: &mut App, ctx: &egui::Context) {
    let t = i18n::t();
    match &mut app.dialogs {
        Dialogs::None => {}
        Dialogs::AddServer(form) => {
            let mut form = form.clone();
            let (submit, cancel, test) = DialogFrame {
                id: "add-server",
                title: t.add_server_title,
                hint: t.add_server_hint,
                width: 460.0,
                primary: t.save,
                danger: false,
                secondary: Some(t.test_connection),
            }
            .show(ctx, |ui| server_form_ui(ui, &mut form));
            if test {
                test_connection(app, &form);
            }
            if submit {
                let config = form.to_config();
                app.config.servers.push(config.clone());
                if form.save_password {
                    secrets::store(&config, &form.password);
                }
                app.servers.push(ServerState::new(config));
                let index = app.servers.len() - 1;
                app.active = index;
                let _ = app.save_config();
                app.connect(index);
                app.dialogs = Dialogs::None;
            } else if cancel {
                app.dialogs = Dialogs::None;
            } else {
                app.dialogs = Dialogs::AddServer(form);
            }
        }
        Dialogs::EditServer(form) => {
            let mut form = form.clone();
            let (submit, cancel, test) = DialogFrame {
                id: "edit-server",
                title: t.edit_server_title,
                hint: t.edit_server_hint,
                width: 460.0,
                primary: t.save,
                danger: false,
                secondary: Some(t.test_connection),
            }
            .show(ctx, |ui| server_form_ui(ui, &mut form));
            if test {
                test_connection(app, &form);
            }
            if submit {
                let config = form.to_config();
                let index = app.active;
                if let Some(server) = app.servers.get_mut(index) {
                    server.config = config.clone();
                }
                if let Some(slot) = app.config.servers.get_mut(index) {
                    *slot = config.clone();
                }
                if form.save_password {
                    secrets::store(&config, &form.password);
                } else if config.save_password {
                    secrets::forget(&config);
                }
                let _ = app.save_config();
                app.connect(index);
                app.dialogs = Dialogs::None;
            } else if cancel {
                app.dialogs = Dialogs::None;
            } else {
                app.dialogs = Dialogs::EditServer(form);
            }
        }
        Dialogs::NewFolder(name) => {
            let mut name_buf = name.clone();
            let mut enter = false;
            let (s1, cancel, _) = DialogFrame {
                id: "new-folder",
                title: t.new_folder,
                hint: t.new_folder_hint,
                width: 360.0,
                primary: t.create,
                danger: false,
                secondary: None,
            }
            .show(ctx, |ui| {
                enter = enter_field(ui, &mut name_buf, t.folder_name);
            });
            let submit = s1 || enter;
            if submit && !name_buf.trim().is_empty() {
                if let Some(server) = app.servers.get(app.active) {
                    let path = server.cwd.join(name_buf.trim());
                    app.worker.send(Cmd::MkCol {
                        server: app.active,
                        path,
                    });
                }
                app.dialogs = Dialogs::None;
            } else if cancel {
                app.dialogs = Dialogs::None;
            } else {
                app.dialogs = Dialogs::NewFolder(name_buf);
            }
        }
        Dialogs::Move {
            sources,
            name,
            cwd,
            overwrite,
        } => {
            let sources = sources.clone();
            let cwd = cwd.clone();
            let mut name_buf = name.clone();
            let mut overwrite_buf = *overwrite;
            let single = sources.len() == 1;
            let mut enter = false;
            let (submit, cancel, _) = DialogFrame {
                id: "move",
                title: if single { t.move_rename_title } else { t.move_title },
                hint: if single { t.move_one_hint } else { t.move_many_hint },
                width: 420.0,
                primary: t.move_item,
                danger: false,
                secondary: None,
            }
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(t.current_dir(&cwd.to_string()))
                        .small()
                        .color(theme::palette(ui.ctx()).text_faint),
                );
                enter = enter_field(
                    ui,
                    &mut name_buf,
                    if single {
                        t.move_one_placeholder
                    } else {
                        t.move_many_placeholder
                    },
                );
                crate::theme::icons::checkbox(ui, &mut overwrite_buf, t.overwrite_existing);
            });
            let submit = submit || enter;
            if submit {
                let trimmed = name_buf.trim();
                if trimmed.is_empty() {
                    app.dialogs = Dialogs::Move {
                        sources,
                        name: name_buf,
                        cwd,
                        overwrite: overwrite_buf,
                    };
                } else {
                    app.submit_move(sources, resolve_move_target(&cwd, trimmed), overwrite_buf);
                    app.dialogs = Dialogs::None;
                }
            } else if cancel {
                app.dialogs = Dialogs::None;
            } else {
                app.dialogs = Dialogs::Move {
                    sources,
                    name: name_buf,
                    cwd,
                    overwrite: overwrite_buf,
                };
            }
        }
        Dialogs::ConfirmDelete { paths } => {
            let paths = paths.clone();
            let (yes, no, _) = DialogFrame {
                id: "confirm-delete",
                title: t.confirm_delete_title,
                hint: t.confirm_delete_hint,
                width: 400.0,
                primary: t.delete,
                danger: true,
                secondary: None,
            }
            .show(ctx, |ui| {
                ui.label(t.will_delete(paths.len()));
                for p in paths.iter().take(10) {
                    ui.label(RichText::new(format!("  {p}")).monospace());
                }
                if paths.len() > 10 {
                    ui.label(
                        RichText::new(t.and_more(paths.len() - 10)).weak(),
                    );
                }
            });
            if yes {
                app.worker.send(Cmd::Delete {
                    server: app.active,
                    paths,
                });
                app.dialogs = Dialogs::None;
            } else if no {
                app.dialogs = Dialogs::None;
            }
        }
        Dialogs::ConfirmMoveOverwrite { pairs, taken } => {
            let pairs = pairs.clone();
            let taken = taken.clone();
            let (yes, no, _) = DialogFrame {
                id: "confirm-move-overwrite",
                title: t.exists_title,
                hint: t.exists_hint,
                width: 400.0,
                primary: t.overwrite,
                danger: true,
                secondary: None,
            }
            .show(ctx, |ui| {
                ui.label(t.n_exist(taken.len()));
                for name in taken.iter().take(10) {
                    ui.label(RichText::new(format!("  {name}")).monospace());
                }
            });
            if yes {
                app.worker.send(Cmd::MoveTo {
                    server: app.active,
                    pairs,
                    overwrite: true,
                });
                app.dialogs = Dialogs::None;
            } else if no {
                app.dialogs = Dialogs::None;
            }
        }
        Dialogs::ConfirmUploadOverwrite { id, local, remote } => {
            let (id, local, remote) = (*id, local.clone(), remote.clone());
            let (yes, no, _) = DialogFrame {
                id: "confirm-upload-overwrite",
                title: t.remote_exists_title,
                hint: t.remote_exists_hint,
                width: 400.0,
                primary: t.overwrite,
                danger: true,
                secondary: None,
            }
            .show(ctx, |ui| {
                ui.label(remote.name().unwrap_or_default().to_owned());
            });
            if yes {
                app.resend_upload(id, local, remote);
                app.dialogs = Dialogs::None;
            } else if no {
                app.dialogs = Dialogs::None;
            }
        }
    }
}

fn server_form_ui(ui: &mut Ui, form: &mut ServerForm) {
    let t = i18n::t();
    // The form is taller than the window on short screens; scroll it rather
    // than letting the modal run off the bottom edge where the buttons vanish.
    egui::ScrollArea::vertical()
        .max_height((ui.ctx().content_rect().height() - 200.0).max(120.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("server-form")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label(t.name);
                    ui.add(
                        TextEdit::singleline(&mut form.name)
                            .hint_text(t.name_placeholder),
                    )
                    .on_hover_text(t.name_hint);
                    ui.end_row();

                    ui.label(t.address);
                    ui.text_edit_singleline(&mut form.base_url);
                    ui.end_row();

                    ui.label(t.path_prefix);
                    ui.text_edit_singleline(&mut form.path_prefix)
                        .on_hover_text(t.path_prefix_hint);
                    ui.end_row();

                    ui.label(t.username);
                    ui.text_edit_singleline(&mut form.username);
                    ui.end_row();

                    ui.label(t.password);
                    ui.add(TextEdit::singleline(&mut form.password).password(true));
                    ui.end_row();

                    ui.label("");
                    crate::theme::icons::checkbox(
                        ui,
                        &mut form.save_password,
                        &t.remember_password(),
                    );
                    ui.end_row();

                    ui.label("");
                    crate::theme::icons::checkbox(ui, &mut form.skip_tls_verify, t.skip_tls);
                    ui.end_row();

                    ui.label("");
                    crate::theme::icons::checkbox(ui, &mut form.use_proxy, t.use_proxy);
                    ui.end_row();

                    ui.label(t.backup_dirs_label);
                    ui.add(
                        TextEdit::multiline(&mut form.upload_backup_dirs)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text(t.backup_dirs_placeholder),
                    )
                    .on_hover_text(t.backup_dirs_hint);
                    ui.end_row();
                    ui.label("");
                    ui.label(RichText::new(t.backup_dirs_hint).small().color(
                        theme::palette(ui.ctx()).text_faint,
                    ));
                    ui.end_row();
                });
        });
}

/// Ask the worker to probe a server.
///
/// The outcome arrives as [`Ev::TestResult`] on a later frame, so the dialog
/// stays responsive while a slow or unreachable host times out.
fn test_connection(app: &mut App, form: &ServerForm) {
    let config = form.to_config();
    // An empty password field means "use the stored one", same as connecting.
    let password = if form.password.is_empty() {
        secrets::load(&config).unwrap_or_default()
    } else {
        form.password.clone()
    };
    let credentials = if form.username.is_empty() {
        None
    } else {
        Some(Credentials {
            username: form.username.clone(),
            password,
        })
    };
    app.set_status(i18n::t().testing_connection, false);
    app.ui.testing_connection = true;
    app.worker.send(Cmd::TestConnection {
        config,
        credentials,
    });
}

impl ServerForm {
    pub fn from_config(_index: usize, config: &ServerConfig) -> Self {
        Self {
            name: config.name.clone(),
            base_url: config.base_url.clone(),
            path_prefix: config.path_prefix.clone(),
            username: config.username.clone(),
            password: secrets::load(config).unwrap_or_default(),
            save_password: config.save_password,
            skip_tls_verify: config.skip_tls_verify,
            use_proxy: config.use_proxy,
            upload_backup_dirs: config.upload_backup_dirs.join("
"),
        }
    }

    pub fn to_config(&self) -> ServerConfig {
        let base_url = self.base_url.trim().trim_end_matches('/').to_owned();
        let alias = self.name.trim().to_owned();
        ServerConfig {
            // Only an explicit alias is stored. When it is empty the display
            // name is derived from the address on demand (see
            // `ServerConfig::display_name`), so it stays correct if the
            // address is edited later.
            name: alias,
            base_url,
            path_prefix: self.path_prefix.trim().trim_matches('/').to_owned(),
            username: self.username.trim().to_owned(),
            save_password: self.save_password,
            skip_tls_verify: self.skip_tls_verify,
            use_proxy: self.use_proxy,
            download_dir: directories::UserDirs::new()
                .and_then(|d| d.download_dir().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from(".")),
            upload_backup_dirs: self
                .upload_backup_dirs
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect(),
        }
    }
}
