//! The Explorer-style chrome: server switcher, address bar, folder tree,
//! file table, dialogs and transfer queue.
//!
//! All state lives in `App`; widgets only mutate it and send `Cmd`s. Anything
//! network-bound goes through `worker`, so drawing never blocks.

use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{Align, Color32, Key, Layout, RichText, Sense, TextEdit, Ui};
use egui_extras::{Column, TableBuilder};

use crate::api::Credentials;
use crate::config::{Config, ServerConfig, UiConfig};
use crate::remote_path::RemotePath;
use crate::state::{
    ConnStatus, Entry, SearchHit, ServerState, SortKey, find_tree_node, set_tree_children,
    tree_children,
};
use crate::i18n::{self, Lang};
use crate::worker::{Cmd, Ev, TransferId, Worker};
use crate::{secrets, theme};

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
            config.ui.sidebar_width
        } else {
            240.0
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

    fn save_config(&mut self) {
        self.config.ui = UiConfig {
            theme: self.ui.theme.clone(),
            view: self.ui.view_mode.as_config().into(),
            sidebar_width: self.ui.sidebar_width,
            language: self.ui.language.as_config().into(),
        };
        if let Err(e) = self.config.save() {
            self.ui.status = Some((i18n::t().save_config_failed(&e.to_string()), true));
        } else {
            self.config_dirty = false;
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
            match ev {
                Ev::Connected { server, result } => {
                    let Some(state) = self.servers.get_mut(server) else {
                        continue;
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
                        continue;
                    };
                    state.apply_listing(req, result);
                }
                Ev::TreeLoaded { server, result } => {
                    let Some(state) = self.servers.get_mut(server) else {
                        continue;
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
                        continue;
                    };
                    if req < state.search_req {
                        continue;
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
                    } else {
                        self.config_dirty = false;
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
        ctx.request_repaint();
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

    // Keyboard shortcuts are handled before widgets so they win against
    // text fields that also look at Enter.
    handle_shortcuts(app, ui);

    top_bar(app, ui);
    status_bar(app, ui);
    bottom_bar(app, ui);

    let p = theme::palette(ui.ctx());
    egui::Panel::left("tree")
        .default_size(app.ui.sidebar_width)
        .resizable(true)
        .frame(egui::Frame::NONE.fill(p.bg_panel))
        .show(ui, |ui| tree_panel(app, ui));
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(p.bg))
        .show(ui, |ui| file_panel(app, ui));

    dialogs(app, ui.ctx());
    settings_window(app, ui.ctx());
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

/// Width of the search box in the top bar.
const SEARCH_BOX_WIDTH: f32 = 160.0;

fn top_bar(app: &mut App, ui: &mut Ui) {
    let chrome = egui::Frame::NONE
        .fill(theme::palette(ui.ctx()).bg_panel)
        .inner_margin(egui::Margin::symmetric(8, 0));
    egui::Panel::top("toolbar")
        .frame(chrome)
        .show(ui, |ui| {
        ui.add_space(4.0);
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
                ui.separator();
                search_box(app, ui);
                ui.separator();

                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    server_switcher(app, ui);
                    ui.separator();
                    nav_buttons(app, ui);
                    ui.separator();
                    address_bar(app, ui);
                });
            });
        });
        ui.add_space(4.0);
    });
}

fn server_switcher(app: &mut App, ui: &mut Ui) {
    let t = i18n::t();
    let current = app
        .servers
        .get(app.active)
        .map(|s| (s.config.display_name(), s.status))
        .unwrap_or_else(|| (t.no_server.into(), ConnStatus::Disconnected));

    egui::ComboBox::from_id_salt("server-switcher")
        .selected_text(server_label(&current.0, current.1))
        .width(200.0)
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
}

fn server_label(name: &str, status: ConnStatus) -> String {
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

/// Height of the address bar and search box, in points. Both are fixed so
/// switching between the breadcrumb and the editor, or focusing the search
/// box, cannot change the toolbar's height.
const BAR_TEXT_HEIGHT: f32 = 20.0;
/// Vertical padding inside those boxes.
const BAR_TEXT_MARGIN_Y: i8 = 2;
/// Total height of one bar control including its padding.
const BAR_HEIGHT: f32 = BAR_TEXT_HEIGHT + 2.0 * BAR_TEXT_MARGIN_Y as f32;

fn bar_margin() -> egui::Margin {
    egui::Margin::symmetric(6, BAR_TEXT_MARGIN_Y)
}

/// Lay out the bar at exactly [`BAR_HEIGHT`], whatever the contents measure.
///
/// The two address-bar faces (breadcrumb and editor) are built from
/// different widgets whose natural heights differ; pinning the row here is
/// what keeps the toolbar from jumping when the user switches between them.
fn bar_row(ui: &mut Ui, width: f32, add_contents: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, BAR_HEIGHT), Sense::hover());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.set_width(width);
    add_contents(&mut child);
}

fn address_bar(app: &mut App, ui: &mut Ui) {
    // The right cluster has already been laid out, so only the truly
    // remaining width is available here.
    let width = ui.available_width().max(120.0);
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
        bar_row(ui, width, |ui| {
            let frame = egui::Frame::new()
                .fill(ui.visuals().extreme_bg_color)
                .inner_margin(bar_margin());
            frame.show(ui, |ui| {
                // Fixed width keeps the toolbar from reflowing as the path
                // changes; the crumbs clip horizontally if they get too long.
                ui.set_width(width - 2.0 * bar_margin().left as f32);
                ui.set_height(BAR_TEXT_HEIGHT);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let mut jump: Option<RemotePath> = None;
                    for (i, (path, name)) in crumbs.iter().enumerate() {
                        if i > 0 {
                            ui.label(RichText::new("›").weak());
                        }
                        if ui
                            .add(egui::Label::new(name).sense(Sense::click()).truncate())
                            .clicked()
                        {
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
            });
        });
    } else {
        bar_row(ui, width, |ui| {
            let resp = ui.add(
                TextEdit::singleline(&mut app.ui.address)
                    .desired_width(width - 2.0 * bar_margin().left as f32)
                    // Same box size as the breadcrumb, so switching between
                    // the two does not move the toolbar.
                    .min_size(egui::vec2(
                        width - 2.0 * bar_margin().left as f32,
                        BAR_TEXT_HEIGHT,
                    ))
                    .margin(bar_margin())
                    .hint_text(i18n::t().address_hint),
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
    // Pin the row height like the address bar does: the text field's focus
    // styling widens its frame stroke, and letting the row follow that would
    // make the toolbar grow and shrink as the field is clicked.
    let width = 16.0 + 4.0 + SEARCH_BOX_WIDTH + 20.0;
    bar_row(ui, width, |ui| {
        // A painted magnifier instead of an emoji, so it matches the toolbar.
        let p = theme::palette(ui.ctx());
        let (icon_rect, _) = ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
        crate::theme::icons::paint(
            ui.painter(),
            crate::theme::icons::Icon::Search,
            icon_rect,
            p.text_faint,
            p.bg_panel,
        );
        ui.add_enabled_ui(enabled, |ui| {
            let resp = ui.add(
                TextEdit::singleline(&mut app.ui.search_input)
                    .desired_width(SEARCH_BOX_WIDTH)
                    .min_size(egui::vec2(SEARCH_BOX_WIDTH, BAR_TEXT_HEIGHT))
                    .margin(bar_margin())
                    .hint_text(if enabled {
                        t.search_hint
                    } else {
                        t.search_disabled
                    }),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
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
            if !app.ui.search_input.is_empty()
                && crate::theme::icons::icon_button(
                    ui,
                    crate::theme::icons::Icon::Close,
                    true,
                    t.clear_search,
                )
                .clicked()
            {
                app.ui.search_input.clear();
                if let Some(server) = app.servers.get_mut(app.active) {
                    server.search_results = None;
                }
            }
        });
    });
}

fn status_bar(app: &mut App, ui: &mut Ui) {
    let t = i18n::t();
    egui::Panel::bottom("status")
        .frame(egui::Frame::NONE
            .fill(theme::palette(ui.ctx()).bg_panel)
            .inner_margin(egui::Margin::symmetric(8, 0)))
        .show(ui, |ui| {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            // Right-aligned widgets are laid out first: a right-to-left layout
            // consumes all remaining width, so anything drawn after it (the
            // status message) would be pushed off-screen.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(server) = app.servers.get(app.active) {
                    if server.status == ConnStatus::Ready {
                        if let Some(user) = &server.user {
                            ui.label(RichText::new(t.user(user)).weak());
                        } else if server.auth_required {
                            // Connected without credentials to a server that
                            // wants them: say so rather than silently showing
                            // an anonymous session.
                            ui.label(
                                RichText::new(t.anonymous).color(ui.visuals().warn_fg_color),
                            );
                        }
                    }
                }
            });

            if let Some(server) = app.servers.get(app.active) {
                match server.status {
                    ConnStatus::Ready => {
                        let total = if let Some(hits) = &server.search_results {
                            hits.len()
                        } else {
                            server.entries.len()
                        };
                        let selected = server.selection.len();
                        ui.label(t.items(total));
                        if selected > 0 {
                            ui.label(t.selected(selected));
                        }
                    }
                    ConnStatus::Connecting => {
                        ui.spinner();
                        ui.label(t.connecting);
                    }
                    ConnStatus::Failed => {
                        let msg = server.error.clone().unwrap_or_default();
                        ui.colored_label(ui.visuals().error_fg_color, t.connect_failed(&msg));
                        if ui.small_button(t.retry).clicked() {
                            app.connect(app.active);
                        }
                    }
                    ConnStatus::Disconnected => {
                        ui.label(t.disconnected);
                    }
                }
            } else {
                ui.label(t.add_server_first);
            }
            // A completed "save as" gets its own hint, independent of the
            // transient status message: it stays until dismissed so the user
            // can always find out where the file went.
            if let Some(path) = app.ui.saved_file.clone() {
                if app.ui.status.is_none() {
                    ui.separator();
                }
                // Long paths ellipsise instead of stretching the bar.
                ui.add(
                    egui::Label::new(t.saved_to(&path.display().to_string()))
                        .truncate()
                        .selectable(false),
                )
                .on_hover_text(path.display().to_string());
                if ui
                    .small_button(t.open_containing_folder)
                    .on_hover_text(t.reveal_hint)
                    .clicked()
                {
                    // Pass the file itself so the file manager can select it.
                    if let Err(e) = crate::shell::reveal_in_folder(&path) {
                        app.set_status(t.cant_open_folder(&e.to_string()), true);
                    }
                }
                if ui.small_button("✕").clicked() {
                    app.ui.saved_file = None;
                }
            } else if let Some((msg, is_err)) = app.ui.status.clone() {
                ui.separator();
                if is_err {
                    ui.colored_label(ui.visuals().error_fg_color, msg);
                } else {
                    ui.add(
                        egui::Label::new(msg).truncate().selectable(false),
                    );
                }
                if ui.small_button("✕").clicked() {
                    app.ui.status = None;
                }
            }
            // Live progress for running transfers. A transient message (e.g.
            // the "uploaded" note) takes precedence, so this only appears
            // while something is actually moving.
            if app.ui.status.is_none() && app.ui.saved_file.is_none() {
                running_transfer(app, ui);
            }
        });
    });
}

/// Progress of the first running transfer, shown compactly in the status
/// bar. The full queue lives in the transfers panel; this is the at-a-glance
/// view while the panel is collapsed or has scrolled away.
fn running_transfer(app: &mut App, ui: &mut Ui) {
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

    ui.separator();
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
    ui.label(format!("{arrow} {verb} {name}"))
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
                    .desired_width(160.0)
                    .desired_height(10.0)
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
        ui.label(RichText::new(t.more_transfers(others)).weak());
    }
    if ui.small_button("✕").on_hover_text(t.cancel_hint).clicked() {
        app.worker.send(Cmd::Cancel { id });
    }
}

fn bottom_bar(app: &mut App, ui: &mut Ui) {
    if app.transfers.is_empty() {
        return;
    }
    // `t` is taken by the loop below (one transfer); the strings are `text`.
    let text = i18n::t();
    egui::Panel::bottom("transfers").show(ui, |ui| {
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
                        ui.label(RichText::new(text.done).color(Color32::from_rgb(80, 170, 80)));
                        clear_done = true;
                    }
                    TransferState::Failed(msg) => {
                        ui.colored_label(ui.visuals().error_fg_color, text.failed(msg));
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

fn tree_panel(app: &mut App, ui: &mut Ui) {
    let t = i18n::t();
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(t.navigation)
                .strong()
                .size(crate::theme::tokens::font::BODY),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if crate::theme::icons::icon_button(
                ui,
                crate::theme::icons::Icon::Refresh,
                true,
                t.refresh,
            )
            .clicked()
            {
                app.refresh_current();
            }
        });
    });
    ui.add_space(4.0);
    ui.separator();

    // Copy what the tree needs, then release the borrow of `app.servers` so
    // `app.icons` can be borrowed mutably below.
    let (ready, cwd) = match app.servers.get(app.active) {
        Some(server) => (server.is_ready(), server.cwd.clone()),
        None => {
            ui.label(t.no_servers);
            return;
        }
    };
    if !ready {
        ui.label(RichText::new(t.browse_after_connect).weak());
        return;
    }
    let mut clicked: Option<(RemotePath, bool)> = None;
    let mut open_path: Option<RemotePath> = None;
    let icons = &mut app.icons;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // The root node stays (it is the way back to the share root), but
            // it is labelled "/" rather than the server name, because that
            // name already appears in the server picker above.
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

/// Draw one tree row plus, if expanded, its children.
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

fn expander_state(children: Option<&[crate::state::TreeNode]>, expanded: bool, loading: bool) -> Expander {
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
    // The root row is labelled with the server's display name (alias, else
    // host:port), set when the tree root node is created.
    let label_text = &node.name;
    ui.horizontal(|ui| {
        ui.add_space(depth as f32 * 14.0);
        let state = expander_state(children, node.expanded, node.loading);
        if draw_expander(ui, &state) {
            *clicked = Some((node.path.clone(), !node.expanded));
        }
        let selected = &node.path == cwd;
        let resp = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let type_label = icons.type_label(&node.name, true);
            icons.show(ui, &node.name, true, &type_label);
            ui.add(egui::Button::selectable(selected, label_text))
        });
        let resp = resp.inner;
        if resp.clicked() {
            *open_path = Some(node.path.clone());
        }
        if resp.double_clicked() {
            *clicked = Some((node.path.clone(), true));
        }
    });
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

/// Draw the expand/collapse chevron, sized to match a file manager's.
///
/// Painted rather than drawn from a glyph: the triangle then has exact,
/// DPI-independent dimensions and sits centred in a fixed hit area, which the
/// unicode arrows do not (they vary in width between fonts).
fn draw_expander(ui: &mut Ui, state: &Expander) -> bool {
    const BOX: f32 = 18.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(BOX, BOX), Sense::click());
    let centre = rect.center();
    let visuals = ui.style().interact(&resp);
    let color = if resp.hovered() {
        visuals.text_color()
    } else {
        ui.visuals().weak_text_color()
    };

    match state {
        Expander::Leaf => {}
        Expander::Loading => {
            // Small dot while the folder listing is in flight.
            ui.painter()
                .circle_filled(centre, 2.0, ui.visuals().weak_text_color());
        }
        Expander::Collapsed => {
            // Right-pointing triangle.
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
            // Down-pointing triangle.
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

    resp.hovered() && resp.clicked()
}

fn file_panel(app: &mut App, ui: &mut Ui) {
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

    let t = i18n::t();
    ui.horizontal(|ui| {
        use crate::theme::icons::{icon_text_button, Icon};
        if icon_text_button(ui, Icon::Upload, t.upload, upload_enabled, t.upload_hint).clicked()
            && let Some(files) = rfd::FileDialog::new().pick_files()
        {
            for f in files {
                app.start_upload(f);
            }
        }
        if icon_text_button(ui, Icon::FolderPlus, t.new_folder, upload_enabled, t.toolbar_new_folder_hint)
            .clicked()
        {
            app.dialogs = Dialogs::NewFolder(String::new());
        }
        if icon_text_button(ui, Icon::Trash, t.delete, delete_enabled, t.delete_hint).clicked() {
            app.dialogs = Dialogs::ConfirmDelete {
                paths: app
                    .servers
                    .get(app.active)
                    .map(|s| s.selection.iter().cloned().collect())
                    .unwrap_or_default(),
            };
        }
        if icon_text_button(ui, Icon::Move, t.move_item, move_enabled, t.move_hint).clicked() {
            app.open_move_dialog();
        }
        if is_readonly {
            ui.label(RichText::new(t.readonly).weak());
        }
        ui.separator();
        // Single toggle: the icon shows what clicking it will switch *to*.
        let (next_icon, next_hint) = match app.ui.view_mode {
            ViewMode::List => (Icon::Grid, t.switch_to_icons),
            ViewMode::Icons => (Icon::List, t.switch_to_list),
        };
        if crate::theme::icons::icon_button(ui, next_icon, true, next_hint).clicked() {
            app.ui.view_mode = match app.ui.view_mode {
                ViewMode::List => ViewMode::Icons,
                ViewMode::Icons => ViewMode::List,
            };
        }
    });
    ui.separator();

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
            ViewMode::List => TABLE_HEADER_HEIGHT,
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

/// Height of the table's header row, in points. The marquee layer must know
/// it to leave the sort labels alone.
const TABLE_HEADER_HEIGHT: f32 = 24.0;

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
fn update_seen(seen: &mut Vec<RemotePath>, rows: &[(RemotePath, egui::Rect)], band: egui::Rect) {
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
fn collect_files(dir: &Path, files: &mut Vec<(PathBuf, Vec<String>)>, rel: &mut Vec<String>) {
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
    let mut copy_path: Option<RemotePath> = None;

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
    TableBuilder::new(ui)
        .id_salt("file-table")
        .striped(true)
        .resizable(false)
        // Make the whole row respond to clicks so selection and double-click
        // work anywhere on the row, not only on the name label.
        .sense(Sense::click())
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().at_least(120.0).clip(true))
        .column(Column::exact(130.0).clip(true))
        // Type names are shell descriptions like "Microsoft Word 文档"; give
        // them enough room to be recognisable, and let long ones ellipsise.
        .column(Column::exact(150.0).clip(true))
        .column(Column::exact(80.0))
        .min_scrolled_height(0.0)
        .header(TABLE_HEADER_HEIGHT, |mut header| {
            let t = i18n::t();
            // `None` marks a column that is not a sort key.
            for (label, key) in [
                (t.col_name, Some(SortKey::Name)),
                (t.col_mtime, Some(SortKey::Mtime)),
                (t.col_type, None),
                (t.col_size, Some(SortKey::Size)),
            ] {
                header.col(|ui| {
                    let Some(key) = key else {
                        // Type is not a sort key, so it gets a plain label.
                        ui.label(label);
                        return;
                    };
                    let arrow = if sort.key == key {
                        match sort.order {
                            crate::state::SortOrder::Asc => " ▲",
                            crate::state::SortOrder::Desc => " ▼",
                        }
                    } else {
                        ""
                    };
                    // Always render the label; the same widget doubles as the
                    // sort toggle, so it must be created whether or not it is
                    // clicked (an early return here would leave the cell blank).
                    if ui
                        .add(egui::Label::new(format!("{label}{arrow}")).sense(Sense::click()))
                        .clicked()
                    {
                        sort.toggle(key);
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
            body.rows(24.0, entries.len(), |mut row| {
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
                            egui::Label::new(&entry.name)
                                .truncate()
                                .selectable(false),
                        );
                    });
                });
                row.col(|ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    ui.label(theme::format_mtime(entry.mtime));
                });
                row.col(|ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    let label = icons.type_label(&entry.name, entry.is_dir);
                    ui.add(egui::Label::new(label).truncate());
                });
                row.col(|ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    if entry.is_dir {
                        ui.label("—");
                    } else {
                        ui.label(theme::format_size(entry.size));
                    }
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
                    if ui.button(t.copy_path).clicked() {
                        copy_path = Some(entry.path.clone());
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
    if let Some(path) = copy_path {
        ui.ctx().copy_text(path.to_string());
        app.set_status(i18n::t().copied_path(&path.to_string()), false);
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
fn file_icons(app: &mut App, ui: &mut Ui) -> Vec<(RemotePath, egui::Rect)> {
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
    let mut copy_path: Option<RemotePath> = None;
    let mods = ui.input(|i| i.modifiers);
    let mut last_click = app.ui.last_click.take();
    let scroll = app.ui.marquee_scroll;
    let mut tiles: Vec<(RemotePath, egui::Rect)> = Vec::new();

    const TILE: f32 = 108.0;
    const ICON: f32 = 48.0;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(delta) = scroll {
                ui.scroll_with_delta(egui::vec2(0.0, delta));
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                // Same reason as the list view: a selectable name would sense
                // drags and sit on top of the marquee layer.
                ui.style_mut().interaction.selectable_labels = false;
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 10.0);
                for entry in &entries {
                    let selected = selection.contains(&entry.path);
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(TILE, TILE + 26.0),
                        Sense::click(),
                    );
                    tiles.push((entry.path.clone(), rect));

                    // Highlight the whole tile when selected or hovered.
                    let bg = if selected {
                        ui.visuals().selection.bg_fill
                    } else if resp.hovered() {
                        ui.visuals().widgets.hovered.bg_fill
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    if bg != egui::Color32::TRANSPARENT {
                        ui.painter()
                            .rect_filled(rect, 4.0, bg.gamma_multiply(0.45));
                    }

                    // Icon, centred horizontally in the tile's upper half.
                    let icon_rect = egui::Rect::from_center_size(
                        egui::pos2(rect.center().x, rect.top() + 8.0 + ICON / 2.0),
                        egui::vec2(ICON, ICON),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(icon_rect)
                            .layout(Layout::centered_and_justified(
                                egui::Direction::LeftToRight,
                            )),
                    );
                    let label = icons.type_label(&entry.name, entry.is_dir);
                    icons.show_sized(&mut child, &entry.name, entry.is_dir, &label, ICON);

                    // Two-line name under the icon, ellipsised.
                    let text_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + 4.0, icon_rect.bottom() + 6.0),
                        egui::pos2(rect.right() - 4.0, rect.bottom()),
                    );
                    let mut text_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(text_rect)
                            .layout(Layout::top_down(Align::Center)),
                    );
                    text_ui.add(
                        egui::Label::new(
                            egui::RichText::new(&entry.name).size(12.0),
                        )
                        .truncate(),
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
                        if ui.button(t.copy_path).clicked() {
                            copy_path = Some(entry.path.clone());
                            ui.close();
                        }
                    });
                }
            });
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
    if let Some(path) = copy_path {
        ui.ctx().copy_text(path.to_string());
        app.set_status(i18n::t().copied_path(&path.to_string()), false);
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
    TableBuilder::new(ui)
        .striped(true)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().at_least(200.0).clip(true))
        .column(Column::initial(90.0))
        .column(Column::initial(120.0))
        .min_scrolled_height(0.0)
        .header(24.0, |mut header| {
            header.col(|ui| {
                ui.label(t.search_results);
            });
            header.col(|ui| {
                ui.label(t.col_type);
            });
            header.col(|ui| {
                ui.label(t.col_size);
            });
        })
        .body(|body| {
            body.rows(24.0, hits.len(), |mut row| {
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
                        ui.label("—");
                    } else {
                        ui.label(theme::format_size(hit.entry.size));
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

fn settings_window(app: &mut App, ctx: &egui::Context) {
    if !app.ui.show_settings {
        return;
    }
    let mut open = true;
    egui::Window::new(i18n::t().settings_title)
        .open(&mut open)
        .resizable(false)
        .collapsible(false)
        .default_width(720.0)
        .min_width(720.0)
        .show(ctx, |ui| {
            let p = theme::palette(ui.ctx());
            // Pin the width: egui sizes windows to their content otherwise,
            // and the settings body would shrink to the widest label.
            ui.set_width(720.0);
            ui.spacing_mut().item_spacing = egui::vec2(
                crate::theme::tokens::space::SM,
                crate::theme::tokens::space::SM,
            );

            // Fixed body height so switching pages never resizes the window.
            let body_h = 420.0;
            ui.horizontal_top(|ui| {
                // ---- sidebar ----
                egui::Frame::NONE
                    .fill(p.bg_panel)
                    .inner_margin(egui::Margin::symmetric(8, 8))
                    .corner_radius(egui::CornerRadius::same(6))
                    .show(ui, |ui| {
                        ui.set_width(148.0);
                        ui.set_height(body_h - 16.0);
                        ui.vertical(|ui| {
                            for tab in SettingsTab::ALL {
                                let selected = app.ui.settings_tab == tab;
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 30.0),
                                    egui::Sense::click(),
                                );
                                if selected {
                                    ui.painter().rect_filled(
                                        rect,
                                        egui::CornerRadius::same(4),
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
                                        egui::CornerRadius::same(4),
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
                            .corner_radius(egui::CornerRadius::same(4))
                            .min_size(egui::vec2(72.0, 28.0)),
                    );
                    if save.clicked() {
                        app.save_config();
                        app.set_status(i18n::t().settings_saved, false);
                    }
                    if ui
                        .add(
                            egui::Button::new(i18n::t().close)
                                .min_size(egui::vec2(72.0, 28.0))
                                .corner_radius(egui::CornerRadius::same(4)),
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

fn settings_appearance(app: &mut App, ui: &mut egui::Ui, ctx: &egui::Context) {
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
        .rect_filled(rect, egui::CornerRadius::same(6), p.bg_sunken);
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
        .rect_filled(rect, egui::CornerRadius::same(6), p.bg_sunken);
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
                        .corner_radius(egui::CornerRadius::same(4))
                        .fill(if active { p.bg_selected } else { p.bg_sunken }),
                )
                .clicked()
            {
                app.ui.view_mode = mode;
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
            egui::CornerRadius::same(6),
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
            egui::CornerRadius::same(6),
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
                .corner_radius(egui::CornerRadius::same(4))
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

/// A modal dialog with one shared look: a title, an optional hint line, the
/// caller's body, then a right-aligned Cancel / primary button pair. Every
/// dialog in the app goes through this so padding, type sizes and button
/// colours stay identical.
struct DialogFrame<'a> {
    id: &'a str,
    title: &'a str,
    hint: &'a str,
    width: f32,
    primary: &'a str,
    danger: bool,
    /// Optional extra button shown left of Cancel (e.g. "测试连接").
    secondary: Option<&'a str>,
}

impl DialogFrame<'_> {
    /// Draw the dialog. Returns `(submit, cancel, secondary)` for the caller
    /// to act on; `secondary` is true only when that button was clicked.
    fn show(self, ctx: &egui::Context, body: impl FnOnce(&mut Ui)) -> (bool, bool, bool) {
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

fn dialogs(app: &mut App, ctx: &egui::Context) {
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
                app.save_config();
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
                app.save_config();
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
                let resp = ui.add(
                    TextEdit::singleline(&mut name_buf)
                        .desired_width(f32::INFINITY)
                        .hint_text(t.folder_name),
                );
                resp.request_focus();
                enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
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
                let resp = ui.add(
                    TextEdit::singleline(&mut name_buf)
                        .desired_width(f32::INFINITY)
                        .hint_text(if single {
                            t.move_one_placeholder
                        } else {
                            t.move_many_placeholder
                        }),
                );
                resp.request_focus();
                enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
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

fn test_connection(app: &mut App, form: &ServerForm) {
    let config = form.to_config();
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
    // Probe on a throwaway worker request: reuse the active slot so the normal
    // event path reports the outcome, but do not disturb the UI's server list.
    let base = config.api_base();
    let result = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let client = crate::api::Client::new(
            base,
            credentials,
            config.use_proxy,
            config.skip_tls_verify,
        )
        .ok()?;
        rt.block_on(client.list(&RemotePath::root())).ok()
    })
    .join()
    .ok()
    .flatten();
    match result {
        Some(listing) if listing.dir_exists => {
            app.set_status(
                i18n::t().connect_ok(
                    listing.allow_upload,
                    listing.allow_delete,
                    listing.allow_search,
                ),
                false,
            );
        }
        Some(_) => app.set_status(i18n::t().test_root_missing, true),
        None => app.set_status(i18n::t().test_failed, true),
    }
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

/// Rows the caller may want in the table for a test; kept here so the module
/// compiles standalone in unit tests.
#[cfg(test)]
mod tests {
    use super::*;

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
        let src = include_str!("app.rs");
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

    #[test]
    fn plan_move_renames_one_and_reparents_many() {
        let root = RemotePath::root();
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
}
