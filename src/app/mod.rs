//! Application state and the window layout.
//!
//! `App` owns everything the UI reads and mutates. The drawing code lives in
//! the sibling modules — `chrome` (toolbars, address bar, status bar), `tree`,
//! `listing` and `settings` — so each file is about one surface. Anything
//! network-bound goes through `worker`, so drawing never blocks.

mod chrome;
mod listing;
mod settings;
#[cfg(test)]
mod tests;
mod tree;

use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{Key, Ui};

use crate::api::Credentials;
use crate::config::{Config, UiConfig};
use crate::i18n::{self, Lang};
use crate::remote_path::RemotePath;
use crate::state::{
    ConnStatus, Entry, SearchHit, ServerState, find_tree_node, set_tree_children, tree_children,
};
use crate::theme::tokens;
use crate::worker::{Cmd, Ev, TransferId, Worker};
use crate::{secrets, theme};

use self::chrome::{bottom_bar, status_bar, top_bar};
use self::listing::{collect_files, file_panel};
use self::settings::{dialogs, settings_window};
use self::tree::tree_panel;

#[derive(Default)]
pub struct App {
    pub config: Config,
    pub worker: Worker,
    pub servers: Vec<ServerState>,
    pub active: usize,
    pub ui: UiState,
    /// Shell file-type icons, extracted once per extension.
    pub icons: crate::icons::IconCache,
    pub transfers: Vec<Transfer>,
    next_transfer_id: TransferId,
    /// Whether the config has unsaved changes.
    pub config_dirty: bool,
    pub dialogs: Dialogs,
}

impl Default for Worker {
    fn default() -> Self {
        Self::spawn()
    }
}

#[derive(Default)]
pub struct UiState {
    /// Address bar contents, edited freely and committed on Enter.
    pub address: String,
    pub address_editing: bool,
    /// Set when the address editor opens, so focus is claimed exactly once.
    /// Re-requesting it every frame would steal focus back from whichever
    /// field the user clicks next, leaving the address bar stuck in edit
    /// mode.
    address_focus: bool,
    pub search_input: String,
    pub show_settings: bool,
    pub sidebar_width: f32,
    pub status: Option<(String, bool)>, // message, is_error
    pub theme: String,
    /// UI language, mirrored from `i18n::lang()` so settings can show the
    /// current choice without a global lookup.
    pub language: Lang,
    /// How the right-hand pane renders entries.
    pub view_mode: ViewMode,
    /// Last file saved through the "另存为" flow, shown with a shortcut to
    /// reveal it in Explorer.
    pub saved_file: Option<PathBuf>,
    /// Which page the settings window is showing.
    pub settings_tab: SettingsTab,
    /// Previous click on a table row, for manual double-click detection.
    /// egui's built-in detection is unreliable here because the row response
    /// is rebuilt every frame.
    last_click: Option<(RemotePath, std::time::Instant)>,
    /// The rubber-band selection in progress over the file listing.
    marquee: Option<Marquee>,
    /// Auto-scroll speed of the current marquee, set by the last frame it was
    /// over a scroll edge. `None` when the pointer is not at an edge.
    marquee_scroll: Option<f32>,
    /// Whether the one-shot startup cleanup has run. Staging cleanup walks
    /// the disk, so it happens once per session rather than every frame.
    startup_cleanup_done: bool,
    /// When the staging directory was last swept, for throttling the
    /// open-file trigger: the app can run for days without a restart.
    last_cleanup: Option<std::time::Instant>,
    /// A "test connection" request is in flight; keeps frames coming so its
    /// result is picked up without the user having to move the mouse.
    pub testing_connection: bool,
    /// Number of files currently dragged over the window, mirrored from egui
    /// so a transition can be traced when the OS drag state is in doubt.
    hovered_files: usize,
}

/// A rubber-band selection being dragged over the file listing.
///
/// Holds only the gesture bookkeeping; the set of covered entries is
/// recomputed from the current row rects every frame, so scrolling and
/// sorting mid-drag stay correct.
#[derive(Debug, Clone)]
struct Marquee {
    /// Where the primary button went down.
    start: egui::Pos2,
    /// Selection that existed before the gesture, restored by Esc.
    original: std::collections::HashSet<RemotePath>,
    /// Selection before the gesture; unioned in when `additive`.
    base: std::collections::HashSet<RemotePath>,
    /// Ctrl/Cmd or Shift was held when the gesture started.
    additive: bool,
    /// Every row the band has covered so far. Rows scrolled out of view can
    /// no longer be hit-tested, and a file manager keeps them selected: this
    /// is what makes dragging past the visible rows hold the whole range.
    /// Kept in listing order so the anchor is stable.
    seen: Vec<RemotePath>,
}

/// Pages in the settings window, in sidebar order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Files,
    Servers,
    About,
}

impl SettingsTab {
    const ALL: [SettingsTab; 4] = [
        SettingsTab::Appearance,
        SettingsTab::Files,
        SettingsTab::Servers,
        SettingsTab::About,
    ];

    fn label(self) -> &'static str {
        let t = i18n::t();
        match self {
            SettingsTab::Appearance => t.tab_appearance,
            SettingsTab::Files => t.tab_files,
            SettingsTab::Servers => t.tab_servers,
            SettingsTab::About => t.tab_about,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    List,
    Icons,
}

impl ViewMode {
    /// Serialised form used by `UiConfig::view`.
    pub fn as_config(self) -> &'static str {
        match self {
            ViewMode::List => "list",
            ViewMode::Icons => "icons",
        }
    }

    /// Inverse of [`Self::as_config`]; unknown values fall back to the list.
    pub fn from_config(value: &str) -> Self {
        if value == "icons" {
            ViewMode::Icons
        } else {
            ViewMode::List
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    Upload,
    Download,
}

#[derive(Debug)]
pub struct Transfer {
    pub id: TransferId,
    pub server: usize,
    pub kind: TransferKind,
    pub name: String,
    pub done: u64,
    pub total: Option<u64>,
    pub state: TransferState,
    /// Local path the transfer reads from or writes to.
    pub local_path: PathBuf,
    /// Download was started by double-clicking a file: open it with the
    /// system default handler once it finishes, like a file manager does.
    pub open_when_done: bool,
    /// For uploads: where the overwritten file was backed up, if it was.
    /// Kept until the transfer finishes so one status line can report both.
    pub backup: Option<RemotePath>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferState {
    Running,
    Done,
    Failed(String),
}

/// Modal dialogs. Only one can be open at a time.
#[derive(Default)]
pub enum Dialogs {
    #[default]
    None,
    AddServer(ServerForm),
    EditServer(ServerForm),
    NewFolder(String),
    ConfirmDelete {
        paths: Vec<RemotePath>,
    },
    /// Move or rename the selected items. One dialog covers both: with one
    /// source the typed value is its new full path (rename), with several it
    /// is the folder they move into.
    Move {
        sources: Vec<RemotePath>,
        name: String,
        cwd: RemotePath,
        overwrite: bool,
    },
    /// An upload's remote target already exists.
    ConfirmUploadOverwrite {
        id: TransferId,
        local: PathBuf,
        remote: RemotePath,
    },
    /// A move found taken destinations; confirming re-sends with overwrite.
    ConfirmMoveOverwrite {
        pairs: Vec<(RemotePath, RemotePath)>,
        taken: Vec<String>,
    },
}

#[derive(Default, Clone)]
pub struct ServerForm {
    pub name: String,
    pub base_url: String,
    pub path_prefix: String,
    pub username: String,
    pub password: String,
    pub save_password: bool,
    pub skip_tls_verify: bool,
    pub use_proxy: bool,
    /// One remote folder per line, as typed in the form.
    pub upload_backup_dirs: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        theme::install_style(&cc.egui_ctx);

        let config = Config::load();
        let theme_name = config.ui.theme.clone();
        theme::apply_theme(&cc.egui_ctx, &theme_name);

        // Language must be installed before any widget draws text.
        let language = Lang::from_config(&config.ui.language);
        i18n::set_lang(language);

        // View mode and sidebar width survive a restart. A width of 0 means
        // the config predates the field (or was never saved).
        let view_mode = ViewMode::from_config(&config.ui.view);
        let sidebar_width = if config.ui.sidebar_width > 0.0 {
            // Clamp here, not in the panel: a config written by an older
            // build (or edited by hand) could be outside the drag range, and
            // the panel would silently correct it on the first frame anyway.
            config
                .ui
                .sidebar_width
                .clamp(tokens::metric::SIDEBAR_MIN, tokens::metric::SIDEBAR_MAX)
        } else {
            tokens::metric::SIDEBAR_W
        };

        let servers = config
            .servers
            .iter()
            .cloned()
            .map(ServerState::new)
            .collect::<Vec<_>>();

        let mut app = Self {
            config,
            worker: Worker::spawn(),
            servers,
            active: 0,
            ui: UiState {
                sidebar_width,
                view_mode,
                theme: theme_name,
                language,
                ..Default::default()
            },
            icons: crate::icons::IconCache::default(),
            transfers: Vec::new(),
            next_transfer_id: 1,
            config_dirty: false,
            dialogs: Dialogs::None,
        };
        // Connect to the first server on startup, if any.
        if !app.servers.is_empty() {
            app.connect(0);
        }
        app
    }

    fn active_state(&self) -> Option<&ServerState> {
        self.servers.get(self.active)
    }

    pub fn connect(&mut self, index: usize) {
        let Some(server) = self.servers.get_mut(index) else {
            return;
        };
        server.status = ConnStatus::Connecting;
        server.error = None;
        let credentials = if server.config.username.is_empty() {
            None
        } else {
            let password = secrets::load(&server.config).unwrap_or_default();
            Some(Credentials {
                username: server.config.username.clone(),
                password,
            })
        };
        let config = server.config.clone();
        self.worker.send(Cmd::Connect {
            server: index,
            config,
            credentials,
        });
    }

    fn navigate(&mut self, path: RemotePath, push: bool) {
        let Some(server) = self.servers.get_mut(self.active) else {
            return;
        };
        server.navigate(path.clone(), push);
        self.ui.address = path.to_string();
        // Navigating from anywhere else (tree, crumbs, Backspace) makes a
        // half-typed address stale, so the editor closes with it.
        self.ui.address_editing = false;
        self.ui.address_focus = false;
        self.request_listing(self.active);
        self.sync_tree_to_cwd();
    }

    fn request_listing(&mut self, index: usize) {
        let Some(server) = self.servers.get_mut(index) else {
            return;
        };
        let req = server.list_req.wrapping_add(1);
        server.list_req = req;
        server.listing_loading = true;
        let path = server.cwd.clone();
        self.worker.send(Cmd::List {
            server: index,
            req,
            path,
        });
    }

    /// Expand a tree node or load its children if needed.
    fn toggle_tree(&mut self, path: &RemotePath, expand: bool) {
        let Some(server) = self.servers.get_mut(self.active) else {
            return;
        };
        let Some(node) = find_tree_node(&server.tree_root, path) else {
            return;
        };
        let needs_load = node.children.is_none() || node.stale;
        let loaded = set_expanded(&mut server.tree_root, path, expand);
        if !loaded {
            return;
        }
        if expand && needs_load {
            set_loading(&mut server.tree_root, path);
            self.worker.send(Cmd::TreeList {
                server: self.active,
                path: path.clone(),
            });
        }
    }

    /// Refresh the current directory and the folder tree.
    ///
    /// The table and the tree are fed by separate requests, so refreshing
    /// only the listing left the tree showing whatever it had cached when the
    /// folder was first expanded — a directory created elsewhere (or by a
    /// server-side backup) never appeared.
    fn refresh_current(&mut self) {
        self.request_listing(self.active);
        self.refresh_tree();
    }

    /// Re-fetch every expanded folder in the tree.
    ///
    /// The table and the tree are fed by separate requests, so refreshing
    /// only the listing left the tree showing whatever it had cached when a
    /// folder was first expanded — a directory created elsewhere (or by a
    /// server-side backup) never appeared.
    fn refresh_tree(&mut self) {
        let Some(server) = self.servers.get_mut(self.active) else {
            return;
        };
        // Reload every expanded node: that is what the tree is showing, and
        // collapsed nodes refetch when they are opened anyway.
        let reload = expanded_paths(&server.tree_root);
        for path in &reload {
            set_loading(&mut server.tree_root, path);
        }
        for path in reload {
            self.worker.send(Cmd::TreeList {
                server: self.active,
                path,
            });
        }
    }

    /// Context-menu download: "save as" semantics. Asks where to put the file
    /// (defaulting to the system Downloads folder) and only starts the transfer
    /// once a destination is chosen.
    fn start_download(&mut self, entry: &Entry) {
        let Some(server) = self.active_state() else {
            return;
        };
        let suggested = if entry.is_dir {
            crate::state::zip_target(&server.config.download_dir, &entry.name)
        } else {
            server.config.download_dir.join(&entry.name)
        };
        let file_name = suggested
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| entry.name.clone());
        let Some(target) = rfd::FileDialog::new()
            .set_directory(&server.config.download_dir)
            .set_file_name(file_name)
            .save_file()
        else {
            // User cancelled the save dialog: nothing to do.
            return;
        };
        self.start_download_to(entry, target, false);
    }

    /// Download every selected item into one folder.
    ///
    /// The save-as dialog only makes sense for a single file, so a
    /// multi-selection gets a folder picker instead: the chosen folder
    /// receives one copy per item, names kept. Folders are still downloaded
    /// as zips by the server, same as the single-item flow.
    fn download_selection(&mut self, entries: &[Entry]) {
        let Some(server) = self.active_state() else {
            return;
        };
        if entries.is_empty() {
            return;
        }
        if entries.len() == 1 {
            self.start_download(&entries[0]);
            return;
        }
        let Some(dir) = rfd::FileDialog::new()
            .set_directory(&server.config.download_dir)
            .pick_folder()
        else {
            return;
        };
        let count = entries.len();
        for (entry, target) in plan_downloads(entries, &dir) {
            self.start_download_to(entry, target, false);
        }
        self.set_status(i18n::t().queued_downloads(count), false);
    }

    /// The selected entries in listing order.
    fn selected_entries(&self) -> Vec<Entry> {
        self.servers
            .get(self.active)
            .map(|server| {
                server
                    .entries
                    .iter()
                    .filter(|entry| server.selection.contains(&entry.path))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The one entry selected, when exactly one row is selected.
    ///
    /// Actions that describe a single item — open, copy link — use this so
    /// they can enable only for unambiguous selections.
    fn single_selected_entry(&self) -> Option<Entry> {
        let server = self.servers.get(self.active)?;
        if server.selection.len() != 1 {
            return None;
        }
        server
            .entries
            .iter()
            .find(|entry| server.selection.contains(&entry.path))
            .cloned()
    }

    /// Download then hand the file to the OS (double-click behaviour).
    fn open_file(&mut self, entry: &Entry) {
        let staging_root = self.config.temp_dir();
        let Some(server) = self.active_state() else {
            return;
        };
        // Stage under the configured directory (default ~/.dufs-desktop),
        // per server, so files from two servers cannot collide.
        let target = staging_root
            .join(crate::shell::sanitize_dir_name(&server.config.display_name()))
            .join(&entry.name);
        self.start_download_to(entry, target, true);
        // Opening a file is exactly when the staging directory grows, so it
        // is the natural moment to sweep it — throttled to once an hour.
        self.maybe_periodic_cleanup();
    }

    /// Sweep the staging directory, deleting files older than the configured
    /// age. Returns the report so a manual run can show what happened.
    fn run_staging_cleanup(&mut self) -> crate::shell::CleanupReport {
        let cleanup = &self.config.temp_cleanup;
        if !cleanup.enabled || cleanup.days == 0 {
            return crate::shell::CleanupReport::default();
        }
        let root = self.config.temp_dir();
        let report = crate::shell::cleanup_older_than(
            &root,
            cleanup.days,
            std::time::SystemTime::now(),
        );
        if !report.is_empty() {
            let msg = i18n::t().cleanup_done(
                report.deleted,
                &theme::format_size(report.freed),
            );
            // Failures are worth surfacing but must not look like a success.
            self.set_status(msg, false);
            if report.failed > 0 {
                self.set_status(i18n::t().cleanup_failed(report.failed), true);
            }
        }
        report
    }

    /// Run the automatic cleanup once per session, on the first frame after
    /// startup. Doing it every frame would hit the disk constantly, and doing
    /// it before the window exists would delay the first paint.
    fn maybe_startup_cleanup(&mut self) {
        if self.ui.startup_cleanup_done {
            return;
        }
        self.ui.startup_cleanup_done = true;
        self.run_staging_cleanup();
        // Recorded even when nothing was deleted, so the hourly trigger below
        // does not fire a second sweep moments after this one.
        self.ui.last_cleanup = Some(std::time::Instant::now());
    }

    /// Sweep after a file was staged, at most once an hour.
    ///
    /// A long-running session never restarts, so the startup sweep alone
    /// would let the staging directory grow for days. An hour is frequent
    /// enough to bound growth and rare enough to stay off the disk.
    fn maybe_periodic_cleanup(&mut self) {
        if !self.config.temp_cleanup.enabled {
            return;
        }
        const INTERVAL: std::time::Duration = std::time::Duration::from_secs(60 * 60);
        if self
            .ui
            .last_cleanup
            .is_some_and(|last| last.elapsed() < INTERVAL)
        {
            return;
        }
        self.run_staging_cleanup();
        self.ui.last_cleanup = Some(std::time::Instant::now());
    }

    fn start_download_to(&mut self, entry: &Entry, target: PathBuf, open_when_done: bool) {
        // A fresh save invalidates the previous "saved to …" hint.
        self.ui.saved_file = None;
        let is_dir = entry.is_dir;
        let id = self.next_transfer_id;
        self.next_transfer_id += 1;
        self.transfers.push(Transfer {
            id,
            server: self.active,
            kind: TransferKind::Download,
            name: entry.name.clone(),
            done: 0,
            total: None,
            state: TransferState::Running,
            local_path: target.clone(),
            open_when_done: open_when_done && !is_dir,
            backup: None,
        });
        self.worker.send(Cmd::Download {
            server: self.active,
            id,
            remote: entry.path.clone(),
            target,
            is_dir,
        });
    }

    /// Upload a local file or an entire local folder tree.
    ///
    /// Folders recurse: every file below it is uploaded to the same relative
    /// path under the current directory, and the intermediate remote folders
    /// are created first.
    fn start_upload(&mut self, local: PathBuf) {
        let cwd = match self.active_state() {
            Some(server) => server.cwd.clone(),
            None => return,
        };
        if !local.is_dir() {
            let Some(name) = local.file_name().and_then(|n| n.to_str()) else {
                return;
            };
            let remote = cwd.join(name);
            self.start_upload_into(local, remote, Vec::new());
            return;
        }

        let Some(folder) = local.file_name().and_then(|n| n.to_str()) else {
            return;
        };
        let root_remote = cwd.join(folder);
        let mut files: Vec<(PathBuf, Vec<String>)> = Vec::new();
        collect_files(&local, &mut files, &mut Vec::new());
        if files.is_empty() {
            self.set_status(i18n::t().no_files_in_folder(folder), false);
            return;
        }
        let total = files.len();
        for (path, rel_dirs) in files {
            let mut remote = root_remote.clone();
            // Every ancestor folder of this file, from the new root down.
            let mut mkdirs = vec![root_remote.clone()];
            for dir in &rel_dirs {
                remote = remote.join(dir);
                mkdirs.push(remote.clone());
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                remote = remote.join(name);
            }
            self.start_upload_into(path, remote, mkdirs);
        }
        self.set_status(i18n::t().queued_uploads(total), false);
    }

    /// Send one file upload, creating any remote parent folders it needs.
    fn start_upload_into(&mut self, local: PathBuf, remote: RemotePath, mkdirs: Vec<RemotePath>) {
        let Some(name) = remote.name().map(str::to_owned) else {
            return;
        };
        let id = self.next_transfer_id;
        self.next_transfer_id += 1;
        self.transfers.push(Transfer {
            id,
            server: self.active,
            kind: TransferKind::Upload,
            name,
            done: 0,
            total: local.metadata().ok().map(|m| m.len()),
            state: TransferState::Running,
            local_path: local.clone(),
            open_when_done: false,
            backup: None,
        });
        let backup_dirs = self
            .servers
            .get(self.active)
            .map(|s| s.config.upload_backup_dirs.clone())
            .unwrap_or_default();
        self.worker.send(Cmd::Upload {
            server: self.active,
            id,
            local,
            remote,
            mkdirs,
            overwrite: false,
            backup_dirs,
        });
    }

    /// Re-send an upload the user just confirmed overwriting.
    fn resend_upload(&mut self, id: TransferId, local: PathBuf, remote: RemotePath) {
        let backup_dirs = self
            .servers
            .get(self.active)
            .map(|s| s.config.upload_backup_dirs.clone())
            .unwrap_or_default();
        self.worker.send(Cmd::Upload {
            server: self.active,
            id,
            local,
            remote,
            mkdirs: Vec::new(),
            overwrite: true,
            backup_dirs,
        });
    }

    /// Open the move dialog for the current selection.
    fn open_move_dialog(&mut self) {
        let Some(server) = self.servers.get(self.active) else {
            return;
        };
        if server.selection.is_empty() {
            return;
        }
        // Guard the action, not just the button: F2 and the context menu
        // reach here too, and a failure should be explained rather than
        // silently ignored.
        if server.selection_is_protected() || server.cwd_is_protected() {
            let msg = i18n::t().protected_path;
            self.set_status(msg, true);
            return;
        }
        // Selection is a HashSet; walking `entries` keeps a stable order.
        let mut sources: Vec<RemotePath> = server
            .entries
            .iter()
            .filter(|e| server.selection.contains(&e.path))
            .map(|e| e.path.clone())
            .collect();
        if sources.is_empty() {
            sources = server.selection.iter().cloned().collect();
        }
        let name = sources
            .first()
            .and_then(|p| p.name())
            .unwrap_or_default()
            .to_owned();
        let cwd = server.cwd.clone();
        self.dialogs = Dialogs::Move {
            sources,
            name,
            cwd,
            overwrite: false,
        };
    }

    /// Send the move dialog's result.
    ///
    /// Each source gets a full destination path: moving several items into a
    /// folder keeps their names, while a single item may be renamed by typing
    /// a different last segment.
    fn submit_move(&mut self, sources: Vec<RemotePath>, target: RemotePath, overwrite: bool) {
        let pairs = plan_move(&sources, &target);
        if pairs.is_empty() || pairs.iter().all(|(from, to)| from == to) {
            return;
        }
        self.worker.send(Cmd::MoveTo {
            server: self.active,
            pairs,
            overwrite,
        });
    }

    /// Write the config to disk. Returns whether it succeeded; on failure the
    /// error is already in the status bar for the caller to leave alone.
    fn save_config(&mut self) -> bool {
        self.config.ui = UiConfig {
            theme: self.ui.theme.clone(),
            view: self.ui.view_mode.as_config().into(),
            sidebar_width: self.ui.sidebar_width,
            language: self.ui.language.as_config().into(),
        };
        if let Err(e) = self.config.save() {
            self.ui.status = Some((i18n::t().save_config_failed(&e.to_string()), true));
            false
        } else {
            self.config_dirty = false;
            true
        }
    }

    /// Save the settings window's contents and close it.
    fn save_settings(&mut self) {
        let saved = self.save_config();
        self.finish_settings_save(saved);
    }

    /// React to a settings save.
    ///
    /// Saving is the end of a settings visit: the window closes and the
    /// outcome is reported in the status bar, where the rest of the app
    /// talks to the user. A failed write keeps the window open so the user
    /// can retry instead of losing the edits. Split from [`Self::save_settings`]
    /// so the rule is testable without touching the real config file.
    fn finish_settings_save(&mut self, saved: bool) {
        if saved {
            self.set_status(i18n::t().settings_saved, false);
            self.ui.show_settings = false;
        }
    }

    /// Switch the right-hand pane's view mode, remembering the choice.
    fn set_view_mode(&mut self, mode: ViewMode) {
        if self.ui.view_mode != mode {
            self.ui.view_mode = mode;
            self.config_dirty = true;
        }
    }

    /// Record a sidebar width the user dragged.
    ///
    /// `default_size` only applies to a freshly opened window, so the panel's
    /// actual width has to be written back or the choice is lost on restart.
    fn set_sidebar_width(&mut self, width: f32) {
        let width = width.clamp(tokens::metric::SIDEBAR_MIN, tokens::metric::SIDEBAR_MAX);
        if (width - self.ui.sidebar_width).abs() > 0.5 {
            self.ui.sidebar_width = width;
            self.config_dirty = true;
        }
    }

    fn set_status(&mut self, msg: impl Into<String>, error: bool) {
        self.ui.status = Some((msg.into(), error));
    }

    /// Drain worker events and fold them into state.
    pub fn poll_worker(&mut self, ctx: &egui::Context) {
        let events = self.worker.drain();
        if events.is_empty() {
            return;
        }
        for ev in events {
            self.apply_event(ev);
        }
        ctx.request_repaint();
    }

    /// Fold one worker event into state.
    ///
    /// Split out from [`Self::poll_worker`] so the event handling can be
    /// tested without a live worker thread.
    fn apply_event(&mut self, ev: Ev) {
        match ev {
            Ev::TestResult { result } => {
                self.ui.testing_connection = false;
                match result {
                    Ok(listing) if listing.dir_exists => {
                        self.set_status(
                            i18n::t().connect_ok(
                                listing.allow_upload,
                                listing.allow_delete,
                                listing.allow_search,
                            ),
                            false,
                        );
                    }
                    Ok(_) => self.set_status(i18n::t().test_root_missing, true),
                    Err(e) => self.set_status(i18n::t().test_failed(&e.to_string()), true),
                }
            }
            Ev::Connected { server, result } => {
                let Some(state) = self.servers.get_mut(server) else {
                    return;
                };
                match result {
                    Ok(info) => {
                        state.status = ConnStatus::Ready;
                        state.user = info.user;
                        state.allow_upload = info.allow_upload;
                        state.allow_delete = info.allow_delete;
                        state.allow_search = info.allow_search;
                        state.allow_archive = info.allow_archive;
                        state.auth_required = info.auth_required;
                        if server == self.active {
                            self.request_listing(server);
                            self.reload_tree_root(server);
                        }
                    }
                    Err(e) => {
                        state.status = ConnStatus::Failed;
                        state.error = Some(e.to_string());
                    }
                }
            }
            Ev::Listed { server, req, result } => {
                let Some(state) = self.servers.get_mut(server) else {
                    return;
                };
                state.apply_listing(req, result);
            }
            Ev::TreeLoaded { server, result } => {
                let Some(state) = self.servers.get_mut(server) else {
                    return;
                };
                match result {
                    Ok(dir) => {
                        let children = tree_children(&dir.path, &dir.listing);
                        set_tree_children(&mut state.tree_root, &dir.path, children);
                    }
                    Err(e) => {
                        // A failed expansion would otherwise spin forever;
                        // drop any in-flight marker and surface the error.
                        clear_tree_loading(&mut state.tree_root);
                        state.error = Some(e.to_string());
                    }
                }
            }
            Ev::Searched { server, req, result } => {
                let Some(state) = self.servers.get_mut(server) else {
                    return;
                };
                if req < state.search_req {
                    return;
                }
                state.search_loading = false;
                match result {
                    Ok((root, listing)) => {
                        let hits = listing
                            .paths
                            .iter()
                            .map(|p| {
                                let rel = p.name.clone();
                                SearchHit {
                                    entry: Entry {
                                        name: rel.clone(),
                                        path: root.join_relative(&rel),
                                        is_dir: p.path_type.is_dir(),
                                        size: p.size,
                                        mtime: p.mtime,
                                    },
                                    rel,
                                }
                            })
                            .collect();
                        state.search_results = Some(hits);
                    }
                    Err(e) => {
                        state.search_results = None;
                        state.error = Some(e.to_string());
                    }
                }
            }
            Ev::Mutated {
                server,
                parents,
                result,
            } => {
                if let Err(e) = result {
                    self.set_status(e.to_string(), true);
                }
                if let Some(state) = self.servers.get_mut(server) {
                    state.invalidate(&parents);
                }
                if server == self.active {
                    self.request_listing(server);
                }
            }
            Ev::TransferProgress {
                server,
                id,
                done,
                total,
            } => {
                let _ = server;
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    t.done = done;
                    if total.is_some() {
                        t.total = total;
                    }
                }
            }
            Ev::TransferDone { server, id, result } => {
                let failed = result.as_ref().err().map(|e| e.to_string());
                let mut to_open: Option<PathBuf> = None;
                // A completed download reports where the file landed, so
                // the user does not have to remember the save dialog.
                let mut saved: Option<PathBuf> = None;
                // Name and backup path of a finished upload, captured
                // before the transfer entry is pruned below.
                let mut finished_upload: Option<(String, Option<RemotePath>)> = None;
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    let kind = t.kind;
                    let local = t.local_path.clone();
                    if failed.is_none() && kind == TransferKind::Upload {
                        finished_upload = Some((t.name.clone(), t.backup.clone()));
                    }
                    t.state = match failed {
                        Some(msg) => TransferState::Failed(msg),
                        None => {
                            t.done = t.total.unwrap_or(t.done);
                            if t.open_when_done {
                                to_open = Some(local.clone());
                            } else if kind == TransferKind::Download {
                                saved = Some(local);
                            }
                            TransferState::Done
                        }
                    };
                }
                if let Some(path) = to_open {
                    if let Err(e) = crate::shell::open_path(&path) {
                        self.set_status(i18n::t().cant_open_file(&e.to_string()), true);
                    }
                }
                if let Some(path) = saved {
                    // The status bar renders this with a "show in folder"
                    // button; no transient message needed.
                    self.ui.saved_file = Some(path);
                    self.ui.status = None;
                }
                // A finished upload says so, naming the file and, if the
                // old one was backed up first, where it went.
                if let Some((name, backup)) = finished_upload {
                    let msg = upload_done_message(&name, backup.as_ref());
                    self.set_status(msg, false);
                }
                if server == self.active {
                    self.request_listing(server);
                }
                // Drop finished transfers after a moment so the queue does
                // not grow forever; failed ones stay visible.
                self.transfers.retain(|t| {
                    !(matches!(t.state, TransferState::Done) && t.id != id)
                });
            }
            Ev::UploadBackedUp { server, id, backup } => {
                // Remembered rather than reported now: the upload's own
                // TransferDone follows immediately, and one message that
                // covers both reads better than two that overwrite each
                // other.
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    t.backup = Some(backup);
                }
                // The backup lands in a folder the tree may not know about
                // yet, so refresh it when this is the visible server.
                if server == self.active {
                    self.refresh_tree();
                }
            }
            Ev::UploadConflict {
                server,
                id,
                local,
                remote,
            } => {
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    t.state = TransferState::Failed(i18n::t().exists_not_overwritten(
                        remote.name().unwrap_or_default(),
                    ));
                }
                self.dialogs = Dialogs::ConfirmUploadOverwrite { id, local, remote };
                let _ = server;
            }
            Ev::MoveConflict {
                server,
                pairs,
                taken,
            } => {
                let _ = server;
                self.dialogs = Dialogs::ConfirmMoveOverwrite { pairs, taken };
            }
            Ev::MoveDone {
                server,
                moved,
                failed,
            } => {
                let _ = server;
                if failed.is_empty() {
                    self.set_status(i18n::t().moved(moved), false);
                } else {
                    let first = &failed[0];
                    let detail = if first.0.is_empty() {
                        first.1.clone()
                    } else {
                        format!("{}：{}", first.0, first.1)
                    };
                    let more = if failed.len() > 1 {
                        i18n::t().also_failed(failed.len())
                    } else {
                        String::new()
                    };
                    let done = if moved > 0 {
                        format!("{}；", i18n::t().moved(moved))
                    } else {
                        String::new()
                    };
                    self.set_status(format!("{done}{detail}{more}"), true);
                }
            }
        }
    }

    fn reload_tree_root(&mut self, index: usize) {
        // The root listing was already fetched by `Connected`; populate the
        // tree lazily from the same request by reusing the table listing.
        let Some(server) = self.servers.get_mut(index) else {
            return;
        };
        let root = RemotePath::root();
        if server.tree_root.is_empty() {
            server.tree_root.push(crate::state::TreeNode {
                name: server.config.display_name(),
                path: root,
                children: None,
                expanded: true,
                loading: false,
                stale: false,
            });
            self.worker.send(Cmd::TreeList {
                server: index,
                path: RemotePath::root(),
            });
        }
    }

    /// Ensure the tree has the path of the current directory expanded, and
    /// load any ancestor folder whose children are not cached yet.
    fn sync_tree_to_cwd(&mut self) {
        let Some(server) = self.servers.get_mut(self.active) else {
            return;
        };
        if !server.is_ready() {
            return;
        }
        let cwd = server.cwd.clone();
        let mut to_load = Vec::new();
        for ancestor in cwd.ancestors() {
            match find_tree_node(&server.tree_root, &ancestor) {
                Some(node) if node.children.is_none() || node.stale => {
                    to_load.push(ancestor.clone())
                }
                Some(_) => {}
                None => continue,
            }
        }
        for path in to_load {
            self.worker.send(Cmd::TreeList {
                server: self.active,
                path,
            });
        }
        if let Some(server) = self.servers.get_mut(self.active) {
            set_expanded_chain(&mut server.tree_root, &cwd);
        }
    }
}

fn clear_tree_loading(nodes: &mut [crate::state::TreeNode]) {
    for node in nodes.iter_mut() {
        node.loading = false;
        if let Some(kids) = &mut node.children {
            clear_tree_loading(kids);
        }
    }
}

fn set_expanded(nodes: &mut [crate::state::TreeNode], path: &RemotePath, expanded: bool) -> bool {
    for node in nodes.iter_mut() {
        if &node.path == path {
            node.expanded = expanded;
            return true;
        }
        if let Some(kids) = &mut node.children
            && set_expanded(kids, path, expanded)
        {
            return true;
        }
    }
    false
}

fn set_loading(nodes: &mut [crate::state::TreeNode], path: &RemotePath) {
    for node in nodes.iter_mut() {
        if &node.path == path {
            node.loading = true;
            node.expanded = true;
            return;
        }
        if let Some(kids) = &mut node.children {
            set_loading(kids, path);
        }
    }
}

/// Every path the tree is currently showing expanded, in display order.
/// Collapsed nodes are skipped: they refetch when opened.
fn expanded_paths(nodes: &[crate::state::TreeNode]) -> Vec<RemotePath> {
    fn walk(nodes: &[crate::state::TreeNode], out: &mut Vec<RemotePath>) {
        for node in nodes {
            if node.expanded {
                out.push(node.path.clone());
                if let Some(kids) = &node.children {
                    walk(kids, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(nodes, &mut out);
    out
}

/// Expand every folder on the way to `target`, nothing else.
fn set_expanded_chain(nodes: &mut [crate::state::TreeNode], target: &RemotePath) {
    let chain: Vec<RemotePath> = target.ancestors().collect();
    fn walk(nodes: &mut [crate::state::TreeNode], chain: &[RemotePath], target: &RemotePath) {
        for node in nodes.iter_mut() {
            if chain.contains(&node.path) {
                node.expanded = true;
                if let Some(kids) = &mut node.children {
                    walk(kids, chain, target);
                }
            } else if &node.path == target {
                node.expanded = true;
            }
        }
    }
    walk(nodes, &chain, target);
}

/// Draw the whole window. Called by `eframe::App::ui`.
pub fn show(app: &mut App, ui: &mut Ui) {
    app.poll_worker(ui.ctx());
    app.maybe_startup_cleanup();
    keep_frames_coming(app, ui.ctx());
    trace_dnd(app, ui.ctx());
    // Files can be dropped anywhere on the window, not only over the list.
    handle_external_drop(app, ui.ctx());

    // Keyboard shortcuts are handled before widgets so they win against
    // text fields that also look at Enter.
    handle_shortcuts(app, ui);

    top_bar(app, ui);
    status_bar(app, ui);
    bottom_bar(app, ui);

    let p = theme::palette(ui.ctx());
    let tree = egui::Panel::left("tree")
        .default_size(app.ui.sidebar_width)
        .size_range(tokens::metric::SIDEBAR_MIN..=tokens::metric::SIDEBAR_MAX)
        .resizable(true)
        .frame(egui::Frame::NONE.fill(p.bg_panel))
        .show(ui, |ui| tree_panel(app, ui));
    app.set_sidebar_width(tree.response.rect.width());
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(p.bg))
        .show(ui, |ui| file_panel(app, ui));

    dialogs(app, ui.ctx());
    settings_window(app, ui.ctx());
    drop_overlay(ui.ctx());
}

/// Upload files dropped anywhere on the window.
///
/// This used to run inside the list view only, so a drop was ignored while the
/// pane showed search results or a placeholder. Reading it here makes the whole
/// window a drop target.
fn handle_external_drop(app: &mut App, ctx: &egui::Context) {
    let dropped: Vec<PathBuf> = ctx.input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|file| file.path().to_path_buf())
            .collect()
    });
    if dropped.is_empty() {
        return;
    }
    trace_line(format!(
        "drop n={} ppp={:.2}",
        dropped.len(),
        ctx.pixels_per_point()
    ));
    if !app.servers.get(app.active).is_some_and(|s| s.is_ready()) {
        app.set_status(i18n::t().err_not_connected, true);
        return;
    }
    for path in dropped {
        app.start_upload(path);
    }
}

/// Visible feedback while files are dragged over the window.
///
/// The system drag image belongs to the source application; on a mixed-DPI
/// multi-monitor setup it can disappear when the pointer crosses the screen
/// boundary. Drawing our own overlay keeps the drop state visible even then.
fn drop_overlay(ctx: &egui::Context) {
    let hovered = ctx.input(|i| i.raw.hovered_files.len());
    if hovered == 0 {
        return;
    }
    // Entering the window may be the only event of the frame.
    ctx.request_repaint();
    let p = theme::palette(ctx);
    let rect = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("dufs-drop-overlay"),
    ));
    painter.rect_filled(rect, egui::CornerRadius::ZERO, p.accent.gamma_multiply(0.08));
    painter.rect_stroke(
        rect.shrink(8.0),
        egui::CornerRadius::same(tokens::radius::CARD),
        egui::Stroke::new(2.0, p.accent),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        i18n::t().drop_to_upload(hovered),
        egui::FontId::proportional(tokens::font::SUBHEAD),
        p.text,
    );
}

/// Mirror egui's hovered-file count and log transitions when tracing is on.
///
/// `DUFS_TRACE_DND=1` writes `%TEMP%\dufs-dnd.log`; the log distinguishes "the
/// OS never entered the window" from "it entered and then cancelled the drag",
/// which is what a cross-monitor drag failure looks like from inside the app.
fn trace_dnd(app: &mut App, ctx: &egui::Context) {
    let hovered = ctx.input(|i| i.raw.hovered_files.len());
    if hovered == app.ui.hovered_files {
        return;
    }
    app.ui.hovered_files = hovered;
    trace_line(format!(
        "hovered={hovered} ppp={:.2}",
        ctx.pixels_per_point()
    ));
}

fn trace_line(message: String) {
    use std::io::Write as _;

    if std::env::var_os("DUFS_TRACE_DND").is_none() {
        return;
    }
    let path = std::env::temp_dir().join("dufs-dnd.log");
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| writeln!(file, "{message}"));
}

/// Keep repainting while something is in flight.
///
/// Network results arrive on the worker thread, which cannot wake egui: a
/// finished request would otherwise sit in the queue until the next mouse
/// move. Polling at 10 Hz is cheap and bounds how late a result can show up.
fn keep_frames_coming(app: &App, ctx: &egui::Context) {
    let waiting = app.ui.testing_connection
        || app
            .servers
            .iter()
            .any(|s| s.status == ConnStatus::Connecting || s.listing_loading || s.search_loading)
        || app
            .transfers
            .iter()
            .any(|t| t.state == TransferState::Running);
    if waiting {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

fn handle_shortcuts(app: &mut App, ui: &mut Ui) {
    let input = ui.ctx().input(|i| i.clone());
    if input
        .keys_down
        .contains(&Key::Escape)
    {
        // Esc cancels a marquee in progress, putting the selection back the
        // way it was. egui also aborts the drag itself, so the panel will not
        // re-apply the band this frame.
        if let (Some(marquee), Some(state)) =
            (app.ui.marquee.take(), app.servers.get_mut(app.active))
        {
            state.selection = marquee.original;
        }
        app.ui.marquee_scroll = None;
        app.dialogs = Dialogs::None;
    }
    // Ignore global keys while a text field has focus.
    if ui.ctx().memory(|m| m.focused().is_some()) {
        return;
    }
    // `command` is Ctrl on Windows/Linux and Cmd on macOS.
    if input.modifiers.command && input.key_pressed(Key::A)
        && let Some(state) = app.servers.get_mut(app.active)
    {
        state.selection = state.entries.iter().map(|e| e.path.clone()).collect();
        state.anchor = state.entries.first().map(|e| e.path.clone());
    }
    if input.key_pressed(Key::Delete)
        && app.servers.get(app.active).is_some_and(|s| {
            !s.selection.is_empty() && !s.selection_is_protected()
        })
    {
        app.dialogs = Dialogs::ConfirmDelete {
            paths: app
                .servers
                .get(app.active)
                .map(|s| s.selection.iter().cloned().collect())
                .unwrap_or_default(),
        };
    }
    if input.key_pressed(Key::F5) {
        app.refresh_current();
    }
    if input.key_pressed(Key::Backspace) {
        let parent = app
            .servers
            .get(app.active)
            .and_then(|s| s.cwd.parent());
        if let Some(parent) = parent {
            app.navigate(parent, true);
        }
    }
    // One dialog does both: F2 opens it with the current name filled in, so
    // pressing Enter after typing renames; typing a path moves.
    if input.key_pressed(Key::F2) {
        app.open_move_dialog();
    }
}

fn plan_downloads<'a>(entries: &'a [Entry], dir: &Path) -> Vec<(&'a Entry, PathBuf)> {
    entries
        .iter()
        .map(|entry| {
            let target = if entry.is_dir {
                crate::state::zip_target(&dir.to_path_buf(), &entry.name)
            } else {
                dir.join(&entry.name)
            };
            (entry, target)
        })
        .collect()
}

/// Resolve what the user typed in the move dialog.
///
/// A leading `/` means "from the server root"; anything else is relative to
/// the directory being browsed.
fn resolve_move_target(cwd: &RemotePath, typed: &str) -> RemotePath {
    let typed = typed.trim();
    match typed.strip_prefix('/') {
        Some(abs) => RemotePath::parse(abs),
        None => cwd.join(typed),
    }
}

/// Pair each source with its final destination.
///
/// One item moves *to* the typed path (so typing a different last segment is
/// a rename). Several items move *into* it, keeping their names.
fn plan_move(sources: &[RemotePath], target: &RemotePath) -> Vec<(RemotePath, RemotePath)> {
    if sources.len() == 1 {
        return vec![(sources[0].clone(), target.clone())];
    }
    sources
        .iter()
        .filter_map(|src| {
            src.name()
                .map(|name| (src.clone(), target.join(name)))
        })
        .collect()
}

/// Status text for a finished upload, optionally mentioning the backup.
fn upload_done_message(name: &str, backup: Option<&RemotePath>) -> String {
    match backup {
        Some(backup) => i18n::t().upload_done_backed_up(name, &backup.to_string()),
        None => i18n::t().upload_done(name),
    }
}
