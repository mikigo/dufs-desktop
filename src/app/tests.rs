//! Tests for the app module, driven through real egui frames.

use std::path::PathBuf;

use eframe::egui;
use egui::TextEdit;

use crate::i18n::{self, Lang};
use crate::remote_path::RemotePath;
use crate::config::ServerConfig;
use crate::state::{ConnStatus, Entry, ServerState, SortKey};
use crate::theme;
use crate::theme::tokens;

use super::chrome::{address_bar, running_transfer, server_label, top_bar};
use super::listing::{file_icons, file_panel, update_seen};
use super::settings::{DialogFrame, settings_appearance};
use super::*;

/// Minimal `egui::DroppedFile` for tests.
#[derive(Debug)]
struct TestDroppedFile(std::path::PathBuf);

impl egui::DroppedFile for TestDroppedFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

/// Drive one frame with a synthetic pointer event sequence.
    ///
    /// `App` is built without `App::new`, so no window/theme/worker setup is
    /// needed; only the fields `file_panel` reads are populated.
    fn drag_gesture(events: Vec<egui::Event>) -> (App, egui::Context) {
        i18n::set_lang(Lang::En);
        let ctx = egui::Context::default();
        theme::install_style(&ctx);
        let mut app = App {
            servers: vec![ServerState::new(ServerConfig::default())],
            ..Default::default()
        };
        {
            let state = &mut app.servers[0];
            state.status = ConnStatus::Ready;
            state.entries = (0..8)
                .map(|i| Entry {
                    name: format!("f{i}"),
                    path: RemotePath::root().join(&format!("f{i}")),
                    is_dir: false,
                    size: 0,
                    mtime: 0,
                })
                .collect();
            state.listing_loading = false;
        }
        app.ui.view_mode = ViewMode::List;

        for event in events {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events: vec![event],
                    ..Default::default()
                },
                |ui| file_panel(&mut app, ui),
            );
            output.drop_without_applying_deltas();
        }
        (app, ctx)
    }

    fn press(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Build an `App` with a ready server holding `count` files, for tests
    /// that drive their own event sequence.
    fn test_app(count: usize) -> (App, egui::Context) {
        // The active language is process-wide, and tests run in parallel:
        // pin it so a test that switches to Chinese cannot change the text a
        // layout test measures.
        i18n::set_lang(Lang::En);
        let ctx = egui::Context::default();
        theme::install_style(&ctx);
        let mut app = App {
            servers: vec![ServerState::new(ServerConfig::default())],
            ..Default::default()
        };
        app.ui.language = Lang::En;
        let state = &mut app.servers[0];
        state.status = ConnStatus::Ready;
        state.entries = (0..count)
            .map(|i| Entry {
                name: format!("f{i}"),
                path: RemotePath::root().join(&format!("f{i}")),
                is_dir: false,
                size: 0,
                mtime: 0,
            })
            .collect();
        app.ui.view_mode = ViewMode::List;
        (app, ctx)
    }

    /// The status bar must actually host `running_transfer`: rendering the
    /// whole panel in a test is unreliable (panel layout does not complete
    /// the same way in a bare context), so this checks the wiring directly.
    #[test]
    fn status_bar_calls_the_running_transfer_widget() {
        let src = include_str!("chrome.rs");
        let body = src
            .split("fn status_bar(")
            .nth(1)
            .expect("status_bar body");
        let body = body.split("fn running_transfer(").next().unwrap_or(body);
        assert!(
            body.contains("running_transfer(app, ui)"),
            "status_bar must call running_transfer"
        );
    }

    #[test]
    fn status_bar_draws_progress_for_a_running_transfer() {
        i18n::set_lang(Lang::En);
        let (mut app, ctx) = test_app(2);
        app.transfers.push(Transfer {
            id: 1,
            server: 0,
            kind: TransferKind::Upload,
            name: "big.bin".into(),
            done: 50,
            total: Some(100),
            state: TransferState::Running,
            local_path: PathBuf::from("big.bin"),
            open_when_done: false,
            backup: None,
        });
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 700.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.horizontal(|ui| running_transfer(&mut app, ui));
            },
        );
        // The widget prints the percentage inside the bar; finding that text
        // proves the running-transfer block ran and the bar was shown.
        let text = output
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" | ");
        output.drop_without_applying_deltas();
        assert!(
            text.contains("50%") && text.contains("big.bin"),
            "expected a 50% bar for big.bin, drew: {text}"
        );
    }

    #[test]
    fn upload_status_names_the_file_and_any_backup() {
        i18n::set_lang(Lang::En);
        let plain = upload_done_message("a.txt", None);
        assert!(plain.contains("a.txt"), "{plain}");
        assert!(!plain.to_lowercase().contains("backup"), "{plain}");

        let backup = RemotePath::parse("/backup/a-1.txt");
        let with_backup = upload_done_message("a.txt", Some(&backup));
        assert!(with_backup.contains("a.txt"), "{with_backup}");
        assert!(with_backup.contains("/backup/a-1.txt"), "{with_backup}");

        i18n::set_lang(Lang::Zh);
        assert!(upload_done_message("a.txt", None).contains("a.txt"));
        i18n::set_lang(Lang::En);
    }

    #[test]
    fn expanded_paths_walks_only_open_nodes() {
        use crate::state::TreeNode;
        let leaf = |name: &str, expanded: bool| TreeNode {
            name: name.into(),
            path: RemotePath::root().join(name),
            children: None,
            expanded,
            loading: false,
            stale: false,
        };
        let mut root = leaf("root", true);
        let mut open = leaf("open", true);
        let closed = leaf("closed", false);
        let mut inner = leaf("inner", true);
        inner.path = RemotePath::root().join("open").join("inner");
        open.children = Some(vec![inner]);
        root.path = RemotePath::root();
        root.children = Some(vec![open, closed]);

        let paths: Vec<String> = expanded_paths(&[root])
            .iter()
            .map(|p| p.to_string())
            .collect();
        assert_eq!(paths, vec!["/", "/open", "/open/inner"]);
    }

    /// Regression: clicking Back/Forward used to move only the history
    /// cursor, leaving `cwd` on the old folder, so the list appeared not to
    /// change. Navigating must apply the path the button returned.
    #[test]
    fn back_and_forward_change_the_current_directory() {
        let (mut app, _ctx) = test_app(2);
        app.navigate(RemotePath::parse("/a"), true);
        app.navigate(RemotePath::parse("/a/b"), true);
        assert_eq!(app.servers[0].cwd.to_string(), "/a/b");

        // What the Back button now does.
        let target = app.servers[0].go_back().unwrap();
        app.navigate(target, false);
        assert_eq!(app.servers[0].cwd.to_string(), "/a");
        // Going back must not append a new history entry.
        assert_eq!(app.servers[0].history.len(), 3);

        let target = app.servers[0].go_forward().unwrap();
        app.navigate(target, false);
        assert_eq!(app.servers[0].cwd.to_string(), "/a/b");
        assert_eq!(app.servers[0].history.len(), 3);
    }

    /// Regression: entering either text field must not change the toolbar's
    /// height. Before the fix the address editor grew taller than the
    /// breadcrumb row and the search box grew on focus, so the whole top bar
    /// jumped by a few points every time one of them was clicked.
    #[test]
    fn toolbar_height_is_stable_across_editor_states() {
        let (mut app, ctx) = test_app(4);
        // A window tall enough that nothing wraps.
        let toolbar_height = |app: &mut App| {
            let mut height = 0.0;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let before = ui.cursor().top();
                    top_bar(app, ui);
                    height = ui.cursor().top() - before;
                },
            );
            output.drop_without_applying_deltas();
            height
        };

        // Breadcrumb (not editing).
        app.ui.address_editing = false;
        let crumbs = toolbar_height(&mut app);

        // Address editor open.
        app.ui.address_editing = true;
        app.ui.address_focus = false;
        let editing = toolbar_height(&mut app);
        app.ui.address_editing = false;

        // Search field focused. The id is only used to own the focus; the
        // height is what matters, and it must match the unfocused case.
        let focus_id = egui::Id::unique("search-box-focus-probe");
        ctx.memory_mut(|mem| mem.request_focus(focus_id));
        let search = toolbar_height(&mut app);
        ctx.memory_mut(|mem| mem.surrender_focus(focus_id));

        assert_eq!(
            crumbs, editing,
            "opening the address editor must not resize the toolbar"
        );
        assert_eq!(
            crumbs, search,
            "focusing the search box must not resize the toolbar"
        );
    }

    /// The language picker in settings must update both the stored choice
    /// and the text the rest of the UI reads.
    #[test]
    fn switching_language_updates_the_ui() {
        i18n::set_lang(Lang::En);
        let (mut app, ctx) = test_app(2);
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                ..Default::default()
            },
            |ui| {
                let before = ui.cursor().top();
                settings_appearance(&mut app, ui, &ctx);
                let after = ui.cursor().top();
                assert!(after >= before);
            },
        );
        output.drop_without_applying_deltas();
        assert_eq!(app.ui.language, Lang::En);
        assert_eq!(i18n::t().settings, "Settings");

        // Flip the setting directly and redraw: the strings must follow.
        app.ui.language = Lang::Zh;
        i18n::set_lang(Lang::Zh);
        let output = ctx.run_ui(Default::default(), |ui| {
            settings_appearance(&mut app, ui, &ctx);
        });
        output.drop_without_applying_deltas();
        assert_eq!(i18n::t().settings, "设置");
        i18n::set_lang(Lang::En);
    }

    /// Run one frame over the file panel.
    fn run_panel_frame(app: &mut App, ctx: &egui::Context, event: egui::Event) {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events: vec![event],
                ..Default::default()
            },
            |ui| file_panel(app, ui),
        );
        output.drop_without_applying_deltas();
    }

    /// The regression this guards: the address editor used to call
    /// `request_focus()` every frame, so clicking another field was undone
    /// on the next frame and the address bar never left edit mode.
    /// Clicking elsewhere must end editing.
    #[test]
    fn address_editor_ends_when_focus_moves_away() {
        let (mut app, ctx) = test_app(4);
        app.ui.address_editing = true;
        app.ui.address_focus = true;
        app.ui.address = "/some/where".into();

        // First frame: the editor claims focus once.
        let frame = |app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    // A second text field, to move focus to.
                    let mut other = String::new();
                    ui.add(TextEdit::singleline(&mut other).id_salt("other-field"));
                    address_bar(app, ui);
                },
            );
            output.drop_without_applying_deltas();
        };
        frame(&mut app, &ctx, vec![]);
        assert!(!app.ui.address_focus, "focus must be claimed exactly once");

        // Click the other field: the address editor loses focus and closes.
        let other = egui::pos2(20.0, 20.0);
        frame(
            &mut app,
            &ctx,
            vec![
                egui::Event::PointerMoved(other),
                egui::Event::PointerButton {
                    pos: other,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: other,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        // One more frame: focus loss is reported on the frame after the click.
        frame(&mut app, &ctx, vec![]);
        assert!(
            !app.ui.address_editing,
            "clicking another field must end address editing"
        );
    }

    /// Right-clicking a row that is part of a multi-selection must not
    /// collapse the selection to that one row: the context menu acts on the
    /// whole selection.
    #[test]
    fn right_click_inside_the_selection_keeps_it() {
        let (mut app, ctx) = test_app(8);
        let selected: Vec<RemotePath> = app.servers[0]
            .entries
            .iter()
            .take(3)
            .map(|e| e.path.clone())
            .collect();
        app.servers[0].selection = selected.iter().cloned().collect();

        // Right-click the second row, which is inside the selection.
        let pos = egui::pos2(200.0, 114.0);
        run_panel_frame(&mut app, &ctx, egui::Event::PointerMoved(pos));
        run_panel_frame(
            &mut app,
            &ctx,
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        );
        run_panel_frame(
            &mut app,
            &ctx,
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        );

        assert_eq!(
            app.servers[0].selection.len(),
            3,
            "a right-click inside the selection must keep all of it"
        );
    }

    /// Right-clicking a row outside the selection moves the selection there,
    /// so the menu acts on what was clicked.
    #[test]
    fn right_click_outside_the_selection_selects_that_row() {
        let (mut app, ctx) = test_app(8);
        app.servers[0].selection = app.servers[0]
            .entries
            .iter()
            .take(2)
            .map(|e| e.path.clone())
            .collect();

        // A row further down the list.
        let pos = egui::pos2(200.0, 186.0);
        run_panel_frame(&mut app, &ctx, egui::Event::PointerMoved(pos));
        run_panel_frame(
            &mut app,
            &ctx,
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        );
        run_panel_frame(
            &mut app,
            &ctx,
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        );

        assert_eq!(app.servers[0].selection.len(), 1);
    }

    #[test]
    fn a_drag_over_rows_selects_them_without_clicking() {
        // Press on the first row, drag down past the third, release.
        let (app, _) = drag_gesture(vec![
            egui::Event::PointerMoved(egui::pos2(200.0, 90.0)),
            press(egui::pos2(200.0, 90.0), true),
            egui::Event::PointerMoved(egui::pos2(200.0, 120.0)),
            egui::Event::PointerMoved(egui::pos2(200.0, 150.0)),
            press(egui::pos2(200.0, 150.0), false),
        ]);
        let state = &app.servers[0];
        // Rows start just under the toolbar and the 24px header; the exact
        // count depends on the row height, so assert the gesture produced a
        // contiguous run rather than a single click.
        assert!(
            state.selection.len() > 1,
            "a drag must select several rows, got {}",
            state.selection.len()
        );
        assert!(app.ui.marquee.is_none(), "the gesture must end on release");
    }

    #[test]
    fn ctrl_drag_extends_instead_of_replacing() {
        let ctx = egui::Context::default();
        theme::install_style(&ctx);
        let mut app = App {
            servers: vec![ServerState::new(ServerConfig::default())],
            ..Default::default()
        };
        {
            let state = &mut app.servers[0];
            state.status = ConnStatus::Ready;
            state.entries = (0..8)
                .map(|i| Entry {
                    name: format!("f{i}"),
                    path: RemotePath::root().join(&format!("f{i}")),
                    is_dir: false,
                    size: 0,
                    mtime: 0,
                })
                .collect();
            // Something already selected, far away from the drag.
            state.selection.insert(RemotePath::root().join("elsewhere"));
        }
        app.ui.view_mode = ViewMode::List;

        let command = egui::Modifiers {
            command: true,
            ctrl: true,
            ..Default::default()
        };
        let ctrl_press = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: command,
        };
        let events = vec![
            // A real window reports the modifier state separately; the
            // `modifiers` field on pointer events alone does not update
            // `InputState::modifiers`.
            egui::Event::ModifiersChanged(command),
            egui::Event::PointerMoved(egui::pos2(200.0, 90.0)),
            ctrl_press(egui::pos2(200.0, 90.0), true),
            egui::Event::PointerMoved(egui::pos2(200.0, 150.0)),
            ctrl_press(egui::pos2(200.0, 150.0), false),
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        ];
        for event in events {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events: vec![event],
                    ..Default::default()
                },
                |ui| file_panel(&mut app, ui),
            );
            output.drop_without_applying_deltas();
        }
        let state = &app.servers[0];
        assert!(
            state
                .selection
                .contains(&RemotePath::root().join("elsewhere")),
            "an additive drag must keep the previous selection"
        );
        assert!(state.selection.len() > 1);
    }

    #[test]
    fn a_plain_click_on_a_row_still_selects_just_that_row() {
        // The regression this guards: a drag layer registered behind the rows
        // must not steal plain clicks from them.
        let (app, _) = drag_gesture(vec![
            egui::Event::PointerMoved(egui::pos2(200.0, 90.0)),
            press(egui::pos2(200.0, 90.0), true),
            press(egui::pos2(200.0, 90.0), false),
        ]);
        let state = &app.servers[0];
        assert_eq!(state.selection.len(), 1);
        assert!(state.selection.contains(&RemotePath::root().join("f0")));
    }

    #[test]
    fn a_plain_click_on_empty_space_clears_the_selection() {
        let mut app = App {
            servers: vec![ServerState::new(ServerConfig::default())],
            ..Default::default()
        };
        app.servers[0].status = ConnStatus::Ready;
        app.servers[0]
            .selection
            .insert(RemotePath::root().join("old"));
        app.ui.view_mode = ViewMode::List;

        let ctx = egui::Context::default();
        theme::install_style(&ctx);
        let empty = egui::pos2(600.0, 500.0);
        for event in [
            egui::Event::PointerMoved(empty),
            press(empty, true),
            press(empty, false),
        ] {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events: vec![event],
                    ..Default::default()
                },
                |ui| file_panel(&mut app, ui),
            );
            output.drop_without_applying_deltas();
        }
        assert!(app.servers[0].selection.is_empty());
    }

    #[test]
    fn winnowing_the_band_drops_rows_it_no_longer_covers() {
        use egui::{Rect, pos2};
        let row = |y: f32| {
            (
                RemotePath::root().join(&format!("r{y}")),
                Rect::from_min_max(pos2(0.0, y), pos2(100.0, y + 24.0)),
            )
        };
        let rows = vec![row(0.0), row(24.0), row(48.0)];
        let mut seen = Vec::new();

        update_seen(
            &mut seen,
            &rows,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 72.0)),
        );
        assert_eq!(seen.len(), 3);

        // Shrinking the band deselects the rows that left it.
        update_seen(
            &mut seen,
            &rows,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 30.0)),
        );
        assert_eq!(seen, vec![rows[0].0.clone(), rows[1].0.clone()]);
    }

    #[test]
    fn rows_scrolled_off_screen_stay_selected() {
        use egui::{Rect, pos2};
        let row = |name: &str, y: f32| {
            (
                RemotePath::root().join(name),
                Rect::from_min_max(pos2(0.0, y), pos2(100.0, y + 24.0)),
            )
        };
        let first = row("a", 0.0);
        let second = row("b", 24.0);
        let mut seen = Vec::new();
        update_seen(
            &mut seen,
            &[first.clone(), second.clone()],
            Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 72.0)),
        );

        // Auto-scroll: the first row is no longer rendered, but the band still
        // starts where the gesture began.
        update_seen(
            &mut seen,
            std::slice::from_ref(&second),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 72.0)),
        );
        assert!(
            seen.contains(&first.0),
            "off-screen rows must stay selected"
        );
        assert!(seen.contains(&second.0));
    }

    /// The settings window must keep its remembered position across a
    /// language switch. egui defaults a window's id to its title text, so
    /// before the fix the title changing from "Settings" to "设置" made it a
    /// different window: the remembered area was dropped and the window was
    /// re-centred, which read as a sideways jump.
    #[test]
    fn settings_window_keeps_its_place_across_language_switches() {
        let (mut app, ctx) = test_app(1);
        app.ui.show_settings = true;
        let id = egui::Id::unique("settings-window");

        let run = |app: &mut App| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ui| settings_window(app, ui.ctx()),
            );
            output.drop_without_applying_deltas();
            ctx.memory(|m| m.area_rect(id)).expect("settings window area")
        };

        let before = run(&mut app);
        app.ui.language = Lang::Zh;
        i18n::set_lang(Lang::Zh);
        let after = run(&mut app);
        i18n::set_lang(Lang::En);

        assert_eq!(
            before, after,
            "the settings window must stay put when the language changes: {before:?} vs {after:?}"
        );
    }

    #[test]
    fn dialog_frame_runs_a_full_pass() {
        // Every dialog is drawn through DialogFrame, so exercising it once
        // proves the shared chrome (title, hint, body, buttons) is valid
        // egui. A malformed layout or a bad id would panic here.
        let ctx = egui::Context::default();
        theme::install_style(&ctx);
        ctx.begin_pass(Default::default());
        let mut body_ran = false;
        let (submit, cancel, secondary) = DialogFrame {
            id: "test-dialog",
            title: "标题",
            hint: "提示行",
            width: 400.0,
            primary: "确定",
            danger: false,
            secondary: Some("测试"),
        }
        .show(&ctx, |ui| {
            body_ran = true;
            ui.label("正文");
        });
        let mut out = ctx.end_pass();
        out.textures_delta.clear();
        assert!(body_ran, "the body closure must run");
        // No interaction happened, so no button reports a click.
        assert!(!submit && !cancel && !secondary);
    }

    /// Enter must submit the move/rename dialog.
    ///
    /// The text field asks for focus on every frame, and `request_focus`
    /// claims that focus immediately. Checking `lost_focus()` *after* the
    /// request therefore always reads "still focused", so Enter did nothing
    /// and a rename looked like it had been ignored.
    #[test]
    fn enter_submits_the_rename_dialog() {
        let (mut app, ctx) = test_app(1);
        app.servers[0].selection = [RemotePath::root().join("f0")].into_iter().collect();
        app.open_move_dialog();
        assert!(
            matches!(app.dialogs, Dialogs::Move { .. }),
            "the dialog must open"
        );

        let run = |app: &mut App, events: Vec<egui::Event>| {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| dialogs(app, ui.ctx()),
            );
            out.drop_without_applying_deltas();
        };
        // First frame: the field takes focus.
        run(&mut app, Vec::new());
        // Second frame: type a suffix and press Enter.
        run(
            &mut app,
            vec![
                egui::Event::Text("-renamed".into()),
                egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(
            matches!(app.dialogs, Dialogs::None),
            "Enter must submit the dialog"
        );
    }

    #[test]
    fn precedence_of_sort_arrows() {
        let mut s = crate::state::Sort::default();
        s.toggle(SortKey::Name);
        assert_eq!(s.order, crate::state::SortOrder::Desc);
        s.toggle(SortKey::Size);
        assert_eq!(s.key, SortKey::Size);
        assert_eq!(s.order, crate::state::SortOrder::Asc);
    }

    #[test]
    fn form_normalises_urls_and_prefixes() {
        let form = ServerForm {
            name: " ".into(),
            base_url: "http://h:5000/".into(),
            path_prefix: "/files/".into(),
            username: " u ".into(),
            password: String::new(),
            save_password: false,
            skip_tls_verify: false,
            use_proxy: false,
            upload_backup_dirs: String::new(),
        };
        let cfg = form.to_config();
        assert_eq!(cfg.base_url, "http://h:5000");
        assert_eq!(cfg.path_prefix, "files");
        // A blank alias is stored as blank; the display name is derived from
        // the address, which is what the user sees.
        assert_eq!(cfg.name, "");
        assert_eq!(cfg.display_name(), "h:5000");
        assert_eq!(cfg.username, "u");
        assert_eq!(cfg.api_base(), "http://h:5000/files");
    }

    #[test]
    fn server_label_marks_connection_state() {
        assert!(server_label("nas", ConnStatus::Ready).starts_with("●"));
        assert!(server_label("nas", ConnStatus::Failed).starts_with("○"));
        assert!(server_label("nas", ConnStatus::Connecting).starts_with("◐"));
    }

    #[test]
    fn move_target_resolves_absolute_and_relative() {
        let cwd = RemotePath::parse("/media/movies");
        // Relative names join the browsed directory.
        assert_eq!(
            resolve_move_target(&cwd, "new name").to_string(),
            "/media/movies/new name"
        );
        // A leading slash is absolute, from the server root.
        assert_eq!(
            resolve_move_target(&cwd, "/archive/2026").to_string(),
            "/archive/2026"
        );
        // Whitespace is trimmed, and `..` segments are dropped by RemotePath.
        assert_eq!(resolve_move_target(&cwd, "  ../x  ").to_string(), "/media/movies/x");
    }

    /// The action bar gained the context-menu actions, so it has to stay
    /// inside the pane at the smallest window the app allows (880pt). It is
    /// icon-based for exactly this reason: labelled buttons for every action
    /// overflowed and pushed the view switch off the right edge.
    #[test]
    fn action_bar_fits_the_minimum_window() {
        i18n::set_lang(Lang::En);
        let ctx = egui::Context::default();
        theme::install_style(&ctx);
        let (mut app, _) = test_app(4);
        let width = 880.0 - tokens::metric::SIDEBAR_MIN;
        let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0));

        let mut right = 0.0;
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(pane),
                ..Default::default()
            },
            |ui| {
                file_panel(&mut app, ui);
                right = ui.min_rect().right();
            },
        );
        output.drop_without_applying_deltas();
        assert!(
            right <= pane.right() + 1.0,
            "the action bar overflows the pane at the minimum window width: \
             right edge {right:.0} > {:.0}",
            pane.right()
        );
    }

    /// The download menu item is driven by `selected_entries`, so a
    /// selection kept by a right-click must come back whole and in listing
    /// order.
    #[test]
    fn selected_entries_returns_the_whole_selection_in_order() {
        let (mut app, _) = test_app(8);
        let picked: Vec<RemotePath> = [5usize, 1, 3]
            .iter()
            .map(|&i| app.servers[0].entries[i].path.clone())
            .collect();
        app.servers[0].selection = picked.iter().cloned().collect();

        let selected = app.selected_entries();
        let names: Vec<&str> = selected.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["f1", "f3", "f5"]);
    }

    #[test]
    fn batch_download_keeps_names_and_zips_folders() {
        let dir = PathBuf::from("/tmp/dl");
        let file = Entry {
            name: "notes.txt".into(),
            path: RemotePath::root().join("notes.txt"),
            is_dir: false,
            size: 3,
            mtime: 0,
        };
        let folder = Entry {
            name: "photos".into(),
            path: RemotePath::root().join("photos"),
            is_dir: true,
            size: 0,
            mtime: 0,
        };
        let entries = [file, folder];
        let plan = plan_downloads(&entries, &dir);
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].1, dir.join("notes.txt"));
        assert_eq!(plan[1].1, dir.join("photos.zip"));
    }

    /// Saving from the settings window is the end of the visit: the window
    /// closes and the status bar reports it. The close was the point of the
    /// change — a save used to leave the window up, which made "did it stick?"
    /// ambiguous.
    #[test]
    fn a_successful_settings_save_closes_the_window() {
        let (mut app, _ctx) = test_app(2);
        app.ui.show_settings = true;
        app.ui.status = None;

        app.finish_settings_save(true);

        assert!(!app.ui.show_settings, "save must close the settings window");
        let (msg, is_err) = app.ui.status.clone().expect("a status message");
        assert!(!is_err, "{msg}");
        assert!(!msg.is_empty());
    }

    /// A failed write must keep the window open: the edits are still only in
    /// memory, and closing would look like they had been stored.
    #[test]
    fn a_failed_settings_save_keeps_the_window_open() {
        let (mut app, _ctx) = test_app(2);
        app.ui.show_settings = true;
        app.ui.status = None;

        app.finish_settings_save(false);

        assert!(
            app.ui.show_settings,
            "a failed save must leave the window open to retry"
        );
    }

    /// "Open" and "Copy link" describe a single item, so they must only be
    /// enabled when exactly one row is selected.
    #[test]
    fn single_selected_entry_requires_exactly_one_row() {
        let (mut app, _) = test_app(4);

        app.servers[0].selection.clear();
        assert!(app.single_selected_entry().is_none());

        let first = app.servers[0].entries[0].path.clone();
        app.servers[0].selection.insert(first.clone());
        assert_eq!(
            app.single_selected_entry().map(|e| e.name),
            Some("f0".into())
        );

        let second = app.servers[0].entries[1].path.clone();
        app.servers[0].selection.insert(second);
        assert!(
            app.single_selected_entry().is_none(),
            "a multi-selection has no single item to open or link"
        );
    }

    #[test]
    fn plan_move_renames_one_and_reparents_many() {        let root = RemotePath::root();
        let a = root.join("a.txt");
        let b = root.join("b.txt");
        // Single item: the typed path is the full new path (rename here).
        assert_eq!(
            plan_move(&[a.clone()], &root.join("renamed.txt")),
            vec![(a.clone(), root.join("renamed.txt"))]
        );
        // Several items: each keeps its name under the target folder.
        let target = root.join("archive");
        let pairs = plan_move(&[a.clone(), b.clone()], &target);
        assert_eq!(
            pairs,
            vec![
                (a, target.join("a.txt")),
                (b, target.join("b.txt")),
            ]
        );
    }

    /// Switching the view, or dragging the sidebar, must mark the config dirty:
    /// the values are persisted on exit, and exiting without visiting Settings
    /// used to lose them silently.
    #[test]
    fn view_and_sidebar_changes_are_marked_dirty() {
        let (mut app, _ctx) = test_app(2);
        app.config_dirty = false;

        app.set_view_mode(ViewMode::Icons);
        assert_eq!(app.ui.view_mode, ViewMode::Icons);
        assert!(app.config_dirty, "switching the view must be persisted");

        // Choosing the mode that is already active changes nothing.
        app.config_dirty = false;
        app.set_view_mode(ViewMode::Icons);
        assert!(!app.config_dirty);

        app.set_sidebar_width(320.0);
        assert_eq!(app.ui.sidebar_width, 320.0);
        assert!(app.config_dirty);

        // A width outside the drag range is clamped, and the clamp persists.
        app.config_dirty = false;
        app.set_sidebar_width(10.0);
        assert_eq!(app.ui.sidebar_width, tokens::metric::SIDEBAR_MIN);
        assert!(app.config_dirty);
    }

    /// The sidebar's measured width must settle in one frame. `show()` writes
    /// the panel's actual width back every frame; if the panel reports a
    /// width that differs from the request by more than half a point, every
    /// frame marks the config dirty and the app keeps trying to save.
    #[test]
    fn the_sidebar_width_settles_so_it_stops_marking_the_config_dirty() {
        i18n::set_lang(Lang::En);
        let ctx = egui::Context::default();
        theme::install_style(&ctx);
        let (mut app, _) = test_app(2);

        let mut widths = Vec::new();
        for _ in 0..4 {
            app.config_dirty = false;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    ..Default::default()
                },
                |ui| show(&mut app, ui),
            );
            out.drop_without_applying_deltas();
            widths.push(app.ui.sidebar_width);
        }

        // After the first frame the width must be stable, and no later frame
        // may mark the config dirty on its own.
        assert_eq!(
            widths[1], widths[2],
            "sidebar width keeps changing: {widths:?}"
        );
        assert_eq!(
            widths[2], widths[3],
            "sidebar width keeps changing: {widths:?}"
        );
        assert!(
            !app.config_dirty,
            "a steady layout must not keep marking the config dirty: {widths:?}"
        );
    }

    /// A successful server mutation used to clear `config_dirty`, so unsaved
    /// settings edits looked saved. It must leave them alone.
    #[test]
    fn a_mutation_keeps_unsaved_config_edits() {
        let (mut app, _ctx) = test_app(1);
        app.config_dirty = true;
        app.apply_event(Ev::Mutated {
            server: 0,
            parents: vec![RemotePath::root()],
            result: Ok(()),
        });
        assert!(
            app.config_dirty,
            "a mutation must not mark settings as saved"
        );
    }

    /// The connection test is answered by the worker now; its result must
    /// clear the pending flag and surface the failure.
    #[test]
    fn a_test_result_clears_the_pending_flag() {
        let (mut app, _ctx) = test_app(1);
        app.ui.testing_connection = true;
        app.apply_event(Ev::TestResult {
            result: Err(crate::api::ApiError::NotFound),
        });
        assert!(!app.ui.testing_connection);
        let (msg, is_err) = app.ui.status.clone().expect("status message");
        assert!(is_err && !msg.is_empty(), "{msg}");
    }

    /// The icon grid must use the whole pane and add columns as the window
    /// grows; it used to compute its width inside the scroll view, which lagged
    /// behind a resize and left a wide empty strip on the right.
    #[test]
    fn icon_grid_fills_the_pane_and_grows_with_the_window() {
        i18n::set_lang(Lang::En);

        // Returns (columns in the first row, right edge of that row).
        let layout = |width: f32| -> (usize, f32) {
            let ctx = egui::Context::default();
            theme::install_style(&ctx);
            let (mut app, _) = test_app(40);
            app.ui.view_mode = ViewMode::Icons;
            let mut tiles = Vec::new();
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 700.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    tiles = file_icons(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
            let top = tiles.first().expect("tiles").1.top();
            let cols = tiles
                .iter()
                .take_while(|(_, r)| (r.top() - top).abs() < 0.5)
                .count();
            let right = tiles
                .iter()
                .take(cols)
                .map(|(_, r)| r.right())
                .fold(0.0_f32, f32::max);
            (cols, right)
        };

        let (cols_700, _) = layout(700.0);
        let (cols_900, _) = layout(900.0);
        let (cols_1200, _) = layout(1200.0);
        assert!(cols_700 < cols_900, "{cols_700} vs {cols_900}");
        assert!(cols_900 < cols_1200, "{cols_900} vs {cols_1200}");

        for width in [700.0_f32, 900.0, 1200.0, 1500.0] {
            let (_, right) = layout(width);
            // Filled up to the scrollbar allowance, never beyond the pane.
            assert!(
                right >= width - 40.0,
                "grid leaves a {:.0}pt gap at width {width}",
                width - right
            );
            assert!(right <= width + 1.0, "grid overflows at width {width}");
        }
    }

    /// A drop must be accepted from anywhere in the window, not only from the
    /// list branch: with the search results up, the old handler never ran.
    #[test]
    fn dropped_files_are_uploaded_from_anywhere_on_the_window() {
        i18n::set_lang(Lang::En);
        let (mut app, ctx) = test_app(2);
        app.servers[0].allow_upload = true;
        app.servers[0].search_results = Some(Vec::new());
        let local = std::env::temp_dir().join("dufs-drop-test.txt");
        std::fs::write(&local, b"x").unwrap();

        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                dropped_files: vec![std::sync::Arc::new(TestDroppedFile(local.clone()))],
                ..Default::default()
            },
            |ui| show(&mut app, ui),
        );
        output.drop_without_applying_deltas();
        assert!(
            app.transfers
                .iter()
                .any(|t| t.kind == TransferKind::Upload && t.local_path == local),
            "a dropped file must be queued for upload"
        );
        let _ = std::fs::remove_file(&local);
    }

    /// The OS drag image can vanish on mixed-DPI multi-monitor setups; the app
    /// draws its own overlay so the drop state stays visible.
    #[test]
    fn hovering_files_shows_the_drop_overlay() {
        i18n::set_lang(Lang::En);
        let (mut app, ctx) = test_app(1);
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                hovered_files: vec![egui::HoveredFile {
                    path: Some(PathBuf::from("C:/tmp/drop-me.txt")),
                    mime: "text/plain".into(),
                }],
                ..Default::default()
            },
            |ui| show(&mut app, ui),
        );
        let text = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        output.drop_without_applying_deltas();
        assert!(
            text.contains("Drop to upload 1 item"),
            "overlay text missing, drew: {text}"
        );
    }
