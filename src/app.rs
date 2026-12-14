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
    pub search_input: String,
    pub show_settings: bool,
    pub sidebar_width: f32,
    pub status: Option<(String, bool)>, // message, is_error
    pub theme: String,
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
        match self {
            SettingsTab::Appearance => "外观",
            SettingsTab::Files => "文件",
            SettingsTab::Servers => "服务器",
            SettingsTab::About => "关于",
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
    Rename {
        path: RemotePath,
        name: String,
    },
    ConfirmDelete {
        paths: Vec<RemotePath>,
    },
    /// Move or rename the selected items. `path` is the text being edited;
    /// the prefix shown before it is the current directory.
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
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        theme::install_style(&cc.egui_ctx);

        let config = Config::load();
        let theme_name = config.ui.theme.clone();
        theme::apply_theme(&cc.egui_ctx, &theme_name);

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

    /// Refresh the current directory and expand it in the tree.
    fn refresh_current(&mut self) {
        self.request_listing(self.active);
        if let Some(server) = self.active_state() {
            let cwd = server.cwd.clone();
            let _ = cwd;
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
            self.set_status(format!("文件夹 {folder} 中没有可上传的文件"), false);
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
        self.set_status(format!("已加入上传队列：{total} 个文件"), false);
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
        });
        self.worker.send(Cmd::Upload {
            server: self.active,
            id,
            local,
            remote,
            mkdirs,
            overwrite: false,
        });
    }

    /// Re-send an upload the user just confirmed overwriting.
    fn resend_upload(&mut self, id: TransferId, local: PathBuf, remote: RemotePath) {
        self.worker.send(Cmd::Upload {
            server: self.active,
            id,
            local,
            remote,
            mkdirs: Vec::new(),
            overwrite: true,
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
        };
        if let Err(e) = self.config.save() {
            self.ui.status = Some((format!("保存配置失败：{e}"), true));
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
                    if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                        let kind = t.kind;
                        let local = t.local_path.clone();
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
                            self.set_status(format!("无法打开文件：{e}"), true);
                        }
                    }
                    if let Some(path) = saved {
                        // The status bar renders this with a "show in folder"
                        // button; no transient message needed.
                        self.ui.saved_file = Some(path);
                        self.ui.status = None;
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
                Ev::UploadConflict {
                    server,
                    id,
                    local,
                    remote,
                } => {
                    if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                        t.state = TransferState::Failed(format!(
                            "{} 已存在，未覆盖",
                            remote.name().unwrap_or_default()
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
                        self.set_status(format!("已移动 {moved} 项"), false);
                    } else {
                        let first = &failed[0];
                        let detail = if first.0.is_empty() {
                            first.1.clone()
                        } else {
                            format!("{}：{}", first.0, first.1)
                        };
                        let more = if failed.len() > 1 {
                            format!("（共 {} 项失败）", failed.len())
                        } else {
                            String::new()
                        };
                        let done = if moved > 0 {
                            format!("已移动 {moved} 项；")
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
        && app
            .servers
            .get(app.active)
            .is_some_and(|s| !s.selection.is_empty())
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
    // Shift+F2 moves/renames by path; plain F2 stays the quick rename.
    if input.modifiers.shift && input.key_pressed(Key::F2) {
        app.open_move_dialog();
    } else if input.key_pressed(Key::F2)
        && let Some(server) = app.servers.get(app.active)
        && let Some(entry) = server.selected_entries().first().cloned()
    {
        app.dialogs = Dialogs::Rename {
            path: entry.path.clone(),
            name: entry.name.clone(),
        };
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
                use crate::theme::icons::{icon_button, Icon};
                if icon_button(ui, Icon::Settings, true, "设置").clicked() {
                    app.ui.show_settings = true;
                }
                let (icon, label) = if app.ui.theme == "dark" {
                    (Icon::Sun, "切换到浅色")
                } else {
                    (Icon::Moon, "切换到深色")
                };
                if icon_button(ui, icon, true, label).clicked() {
                    app.ui.theme = if app.ui.theme == "dark" {
                        "light".into()
                    } else {
                        "dark".into()
                    };
                    theme::apply_theme(ui.ctx(), &app.ui.theme);
                    app.config_dirty = true;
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
    let current = app
        .servers
        .get(app.active)
        .map(|s| (s.config.display_name(), s.status))
        .unwrap_or_else(|| ("未添加服务器".into(), ConnStatus::Disconnected));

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
            if ui.button("＋ 添加服务器…").clicked() {
                app.dialogs = Dialogs::AddServer(ServerForm::default());
            }
            if !app.servers.is_empty()
                && ui.button("编辑当前服务器…").clicked()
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

    let (can_back, can_forward) = app
        .servers
        .get(app.active)
        .map(|s| (s.history_idx > 0, s.history_idx + 1 < s.history.len()))
        .unwrap_or((false, false));

    if icon_button(ui, Icon::ChevronLeft, can_back, "后退").clicked()
        && let Some(server) = app.servers.get_mut(app.active)
        && let Some(path) = server.go_back()
    {
        app.ui.address = path.to_string();
        app.request_listing(app.active);
    }
    if icon_button(ui, Icon::ChevronRight, can_forward, "前进").clicked()
        && let Some(server) = app.servers.get_mut(app.active)
        && let Some(path) = server.go_forward()
    {
        app.ui.address = path.to_string();
        app.request_listing(app.active);
    }
    let can_up = app
        .servers
        .get(app.active)
        .is_some_and(|s| !s.cwd.is_root());
    let up_target = app.servers.get(app.active).and_then(|s| s.cwd.parent());
    if icon_button(ui, Icon::ChevronUp, can_up, "上一级").clicked()
        && let Some(parent) = up_target
    {
        app.navigate(parent, true);
    }
    if icon_button(ui, Icon::Refresh, true, "刷新 (F5)").clicked() {
        app.refresh_current();
    }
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
                out.extend(
                    s.cwd
                        .breadcrumbs()
                        .map(|(p, n)| (p, n.to_owned())),
                );
                out
            })
            .unwrap_or_default();
        let frame = egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .inner_margin(egui::Margin::symmetric(6, 2));
        frame.show(ui, |ui| {
            // Fixed width keeps the toolbar from reflowing as the path
            // changes; the crumbs clip horizontally if they get too long.
            ui.set_width(width);
            ui.set_height(20.0);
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
                        app.ui.address =
                            format!("/{}", crumbs.iter().skip(1).map(|(_, n)| n.as_str()).collect::<Vec<_>>().join("/"));
                    }
                }
                if let Some(path) = jump {
                    app.navigate(path, true);
                }
            });
        });
    } else {
        let resp = ui.add(
            TextEdit::singleline(&mut app.ui.address)
                .desired_width(width)
                .hint_text("输入路径后回车，例如 /media/movies"),
        );
        resp.request_focus();
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if enter {
            let text = app.ui.address.trim().to_owned();
            app.ui.address_editing = false;
            if !text.is_empty() {
                app.navigate(RemotePath::parse(&text), true);
            }
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            app.ui.address_editing = false;
        }
    }
}

fn search_box(app: &mut App, ui: &mut Ui) {
    let ready = app.active_state().is_some_and(|s| s.is_ready());
    let enabled = ready && app.active_state().is_some_and(|s| s.allow_search);
    ui.horizontal(|ui| {
        // A painted magnifier instead of an emoji, so it matches the toolbar.
        let p = theme::palette(ui.ctx());
        let (icon_rect, _) =
            ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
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
                .hint_text(if enabled {
                    "搜索当前目录…"
                } else {
                    "服务器未开启搜索"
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
                "清除搜索",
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
                            ui.label(RichText::new(format!("用户 {user}")).weak());
                        } else if server.auth_required {
                            // Connected without credentials to a server that
                            // wants them: say so rather than silently showing
                            // an anonymous session.
                            ui.label(
                                RichText::new("匿名访问").color(ui.visuals().warn_fg_color),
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
                        ui.label(format!("{total} 个项目"));
                        if selected > 0 {
                            ui.label(format!("已选择 {selected} 项"));
                        }
                    }
                    ConnStatus::Connecting => {
                        ui.spinner();
                        ui.label("正在连接…");
                    }
                    ConnStatus::Failed => {
                        let msg = server.error.clone().unwrap_or_default();
                        ui.colored_label(ui.visuals().error_fg_color, format!("连接失败：{msg}"));
                        if ui.small_button("重试").clicked() {
                            app.connect(app.active);
                        }
                    }
                    ConnStatus::Disconnected => {
                        ui.label("未连接");
                    }
                }
            } else {
                ui.label("请先添加一个 dufs 服务器");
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
                    egui::Label::new(format!("已保存到 {}", path.display()))
                        .truncate()
                        .selectable(false),
                )
                .on_hover_text(path.display().to_string());
                if ui
                    .small_button("打开所在文件夹")
                    .on_hover_text("在文件管理器中定位该文件")
                    .clicked()
                {
                    // Pass the file itself so the file manager can select it.
                    if let Err(e) = crate::shell::reveal_in_folder(&path) {
                        app.set_status(format!("无法打开文件夹：{e}"), true);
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
        });
    });
}

fn bottom_bar(app: &mut App, ui: &mut Ui) {
    if app.transfers.is_empty() {
        return;
    }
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
                        if ui.small_button("✕").on_hover_text("取消").clicked() {
                            app.worker.send(Cmd::Cancel { id: t.id });
                        }
                    }
                    TransferState::Done => {
                        ui.label(RichText::new("完成").color(Color32::from_rgb(80, 170, 80)));
                        clear_done = true;
                    }
                    TransferState::Failed(msg) => {
                        ui.colored_label(ui.visuals().error_fg_color, format!("失败：{msg}"));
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
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("文件夹")
                .strong()
                .size(crate::theme::tokens::font::BODY),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if crate::theme::icons::icon_button(
                ui,
                crate::theme::icons::Icon::Refresh,
                true,
                "刷新",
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
            ui.label("没有服务器");
            return;
        }
    };
    if !ready {
        ui.label(RichText::new("连接后可浏览目录").weak());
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
    let (upload_enabled, delete_enabled, has_selection, is_readonly) = {
        let server = &app.servers[app.active];
        (
            server.allow_upload,
            server.allow_delete && !server.selection.is_empty(),
            !server.selection.is_empty(),
            server.user.is_some() && !server.allow_upload,
        )
    };
    // Moving needs write access, not delete: dufs gates MOVE behind upload.
    let move_enabled = upload_enabled && has_selection;

    ui.horizontal(|ui| {
        use crate::theme::icons::{icon_text_button, Icon};
        if icon_text_button(ui, Icon::Upload, "上传", upload_enabled, "上传文件").clicked()
            && let Some(files) = rfd::FileDialog::new().pick_files()
        {
            for f in files {
                app.start_upload(f);
            }
        }
        if icon_text_button(ui, Icon::FolderPlus, "新建文件夹", upload_enabled, "在当前目录新建文件夹")
            .clicked()
        {
            app.dialogs = Dialogs::NewFolder(String::new());
        }
        if icon_text_button(ui, Icon::Trash, "删除", delete_enabled, "删除选中项").clicked() {
            app.dialogs = Dialogs::ConfirmDelete {
                paths: app
                    .servers
                    .get(app.active)
                    .map(|s| s.selection.iter().cloned().collect())
                    .unwrap_or_default(),
            };
        }
        if icon_text_button(ui, Icon::Move, "移动", move_enabled, "移动或重命名选中项").clicked() {
            app.open_move_dialog();
        }
        if is_readonly {
            ui.label(RichText::new("只读").weak());
        }
        ui.separator();
        // Single toggle: the icon shows what clicking it will switch *to*.
        let (next_icon, next_hint) = match app.ui.view_mode {
            ViewMode::List => (Icon::Grid, "切换到图标视图"),
            ViewMode::Icons => (Icon::List, "切换到列表视图"),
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
                ui.label("正在加载…");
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
        match app.ui.view_mode {
            ViewMode::List => file_table(app, ui),
            ViewMode::Icons => file_icons(app, ui),
        }
        handle_drop(app, ui);
    }
}

fn no_server_placeholder(app: &mut App, ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space(80.0);
        ui.heading("还没有服务器");
        ui.add_space(8.0);
        ui.label("添加一个 dufs 服务器地址开始浏览。");
        ui.add_space(16.0);
        if ui.button("＋ 添加服务器").clicked() {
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
            if ui.button("重试连接").clicked() {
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

fn file_table(app: &mut App, ui: &mut Ui) {
    let (can_delete, can_move, mut sort, entries, selection) = {
        let Some(server) = app.servers.get(app.active) else {
            return;
        };
        (
            server.allow_delete,
            server.allow_upload,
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
    let mut download: Option<Entry> = None;
    let mut rename: Option<(RemotePath, String)> = None;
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
        .header(24.0, |mut header| {
            for (label, key) in [
                ("名称", SortKey::Name),
                ("修改时间", SortKey::Mtime),
                ("类型", SortKey::Name),
                ("大小", SortKey::Size),
            ] {
                header.col(|ui| {
                    let arrow = if sort.key == key {
                        match sort.order {
                            crate::state::SortOrder::Asc => " ▲",
                            crate::state::SortOrder::Desc => " ▼",
                        }
                    } else {
                        ""
                    };
                    // Type is not a sort key, so it gets a plain label.
                    if label == "类型" {
                        ui.label(label);
                        return;
                    }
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
        .body(|body| {
            body.rows(24.0, entries.len(), |mut row| {
                let idx = row.index();
                let entry = &entries[idx];
                let selected = selection.contains(&entry.path);
                row.set_selected(selected);
                row.col(|ui| {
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
                    ui.label(theme::format_mtime(entry.mtime));
                });
                row.col(|ui| {
                    let label = icons.type_label(&entry.name, entry.is_dir);
                    ui.add(egui::Label::new(label).truncate());
                });
                row.col(|ui| {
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
                if row_resp.clicked() || row_resp.secondary_clicked() {
                    // `command` is Ctrl on Windows/Linux and Cmd on macOS,
                    // the modifier each platform uses for multi-select.
                    clicked_row = Some((entry.path.clone(), mods.command, mods.shift));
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
                    if ui.button("打开").clicked() {
                        opened = Some(entry.clone());
                        ui.close();
                    }
                    if ui.button(if entry.is_dir { "下载为 ZIP" } else { "下载" }).clicked() {
                        download = Some(entry.clone());
                        ui.close();
                    }
                    if ui
                        .add_enabled(can_delete, egui::Button::new("重命名"))
                        .clicked()
                    {
                        rename = Some((entry.path.clone(), entry.name.clone()));
                        ui.close();
                    }
                    if ui
                        .add_enabled(can_delete, egui::Button::new("删除"))
                        .clicked()
                    {
                        delete_selected = true;
                        ui.close();
                    }
                    if ui
                        .add_enabled(can_move, egui::Button::new("移动 / 重命名"))
                        .clicked()
                    {
                        // Act on the whole selection, like a file manager.
                        move_selection = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("复制路径").clicked() {
                        copy_path = Some(entry.path.clone());
                        ui.close();
                    }
                });
            });
        });

    if let Some(state) = app.servers.get_mut(app.active) {
        if state.sort != sort {
            state.sort = sort;
            state.sort_entries();
        }
    }
    app.ui.last_click = last_click;
    if let Some((path, ctrl, shift)) = clicked_row {
        if let Some(state) = app.servers.get_mut(app.active) {
            state.click_row(&path, ctrl, shift);
        }
    }
    if let Some(entry) = opened {
        open_entry(app, &entry);
    }
    if let Some(entry) = download {
        app.start_download(&entry);
    }
    if let Some((path, name)) = rename {
        app.dialogs = Dialogs::Rename { path, name };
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
        app.set_status(format!("已复制路径 {path}"), false);
    }
    if move_selection {
        app.open_move_dialog();
    }
}

/// Icon (thumbnail) view: a wrapped grid of large icons with the name below.
///
/// Shares the selection / double-click / context-menu behaviour of the list
/// view; only the layout differs.
fn file_icons(app: &mut App, ui: &mut Ui) {
    let (can_delete, can_move, entries, selection) = {
        let Some(server) = app.servers.get(app.active) else {
            return;
        };
        (
            server.allow_delete,
            server.allow_upload,
            server.entries.clone(),
            server.selection.clone(),
        )
    };
    let icons = &mut app.icons;
    let mut clicked_row: Option<(RemotePath, bool, bool)> = None;
    let mut opened: Option<Entry> = None;
    let mut download: Option<Entry> = None;
    let mut rename: Option<(RemotePath, String)> = None;
    let mut delete_selected = false;
    let mut move_selection = false;
    let mut copy_path: Option<RemotePath> = None;
    let mods = ui.input(|i| i.modifiers);
    let mut last_click = app.ui.last_click.take();

    const TILE: f32 = 108.0;
    const ICON: f32 = 48.0;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 10.0);
                for entry in &entries {
                    let selected = selection.contains(&entry.path);
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(TILE, TILE + 26.0),
                        Sense::click(),
                    );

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

                    if resp.clicked() || resp.secondary_clicked() {
                        // Ctrl on Windows/Linux, Cmd on macOS.
                        clicked_row = Some((entry.path.clone(), mods.command, mods.shift));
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
                        if ui.button("打开").clicked() {
                            opened = Some(entry.clone());
                            ui.close();
                        }
                        if ui.button(if entry.is_dir { "下载为 ZIP" } else { "下载" }).clicked() {
                            download = Some(entry.clone());
                            ui.close();
                        }
                        if ui
                            .add_enabled(can_delete, egui::Button::new("重命名"))
                            .clicked()
                        {
                            rename = Some((entry.path.clone(), entry.name.clone()));
                            ui.close();
                        }
                        if ui
                            .add_enabled(can_delete, egui::Button::new("删除"))
                            .clicked()
                        {
                            delete_selected = true;
                            ui.close();
                        }
                        if ui
                            .add_enabled(can_move, egui::Button::new("移动 / 重命名"))
                            .clicked()
                        {
                            move_selection = true;
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("复制路径").clicked() {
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
    if let Some(entry) = download {
        app.start_download(&entry);
    }
    if let Some((path, name)) = rename {
        app.dialogs = Dialogs::Rename { path, name };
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
        app.set_status(format!("已复制路径 {path}"), false);
    }
    if move_selection {
        app.open_move_dialog();
    }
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
        app.set_status(format!("正在打开 {}", entry.name), false);
    }
}

fn search_table(app: &mut App, ui: &mut Ui, hits: &[SearchHit]) {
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
                ui.label("搜索结果");
            });
            header.col(|ui| {
                ui.label("类型");
            });
            header.col(|ui| {
                ui.label("大小");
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
                        if ui.button("打开所在目录").clicked() {
                            opened = Some(hit.entry.clone());
                            ui.close();
                        }
                        if ui.button("下载").clicked() {
                            download = Some(hit.entry.clone());
                            ui.close();
                        }
                    });
                });
                row.col(|ui| {
                    ui.label(if hit.entry.is_dir { "文件夹" } else { "文件" });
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
    egui::Window::new("设置")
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
                        RichText::new("有未保存的更改")
                            .small()
                            .color(p.warn),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let save = ui.add(
                        egui::Button::new(RichText::new("保存").color(egui::Color32::WHITE))
                            .fill(p.accent)
                            .corner_radius(egui::CornerRadius::same(4))
                            .min_size(egui::vec2(72.0, 28.0)),
                    );
                    if save.clicked() {
                        app.save_config();
                        app.set_status("设置已保存", false);
                    }
                    if ui
                        .add(
                            egui::Button::new("关闭")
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
    settings_section(ui, "主题", "界面配色。跟随系统会随操作系统的深浅色切换。");

    let options = [("system", "跟随系统"), ("dark", "深色"), ("light", "浅色")];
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

    settings_section(ui, "视图", "文件列表默认以哪种方式展示。");
    ui.horizontal(|ui| {
        for (mode, label) in [(ViewMode::List, "列表"), (ViewMode::Icons, "图标")] {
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
    settings_section(
        ui,
        "临时目录",
        "双击文件时先下载到这里，再用系统程序打开。",
    );

    ui.add_space(crate::theme::tokens::space::XS);
    ui.horizontal(|ui| {
        let avail = ui.available_width() - 96.0;
        ui.add(
            TextEdit::singleline(&mut app.config.temp_dir)
                .desired_width(avail.max(200.0))
                .hint_text(format!(
                    "留空则使用 {}",
                    crate::config::default_temp_dir().display()
                )),
        );
        if ui
            .add(egui::Button::new("浏览…").min_size(egui::vec2(72.0, 26.0)))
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
        RichText::new(format!("当前使用：{}", app.config.temp_dir().display()))
            .small()
            .color(p.text_faint),
    );

    ui.add_space(crate::theme::tokens::space::LG);

    settings_section(
        ui,
        "下载目录",
        "右键「下载」时另存为对话框的默认位置，跟随系统下载目录。",
    );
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
    settings_section(ui, "服务器", "单击卡片切换，右侧按钮可编辑或删除。");

    if app.servers.is_empty() {
        ui.label(RichText::new("还没有服务器。").color(p.text_faint));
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
        let badge = if server.allow_upload { "可写" } else { "只读" };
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
            "编辑",
            egui::FontId::proportional(crate::theme::tokens::font::CAPTION),
            if edit_resp.hovered() { p.accent } else { p.text_muted },
        );
        ui.painter().text(
            del_resp.rect.center(),
            egui::Align2::CENTER_CENTER,
            "删除",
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
            egui::Button::new("＋ 添加服务器…")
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
    ui.add_space(crate::theme::tokens::space::SM);
    ui.label(
        RichText::new("dufs-desktop")
            .strong()
            .size(crate::theme::tokens::font::TITLE),
    );
    ui.label(
        RichText::new(format!("版本 {}", env!("CARGO_PKG_VERSION")))
            .small()
            .color(p.text_faint),
    );
    ui.add_space(crate::theme::tokens::space::MD);
    ui.label("把 dufs 服务器上的文件，当本地文件用。");
    ui.add_space(crate::theme::tokens::space::MD);

    let path = crate::config::Config::path()
        .map(|p: std::path::PathBuf| p.display().to_string())
        .unwrap_or_else(|| "（无法定位配置目录）".into());
    ui.label(RichText::new("配置文件").small().color(p.text_faint));
    ui.label(RichText::new(path).small().color(p.text_muted));
}

fn dialogs(app: &mut App, ctx: &egui::Context) {
    match &mut app.dialogs {
        Dialogs::None => {}
        Dialogs::AddServer(form) => {
            let mut submit = false;
            let mut cancel = false;
            let mut form = form.clone();
            egui::Modal::new(egui::Id::unique("add-server")).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.heading("添加服务器");
                server_form_ui(ui, &mut form);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("测试连接").clicked() {
                        test_connection(app, &form, ui);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("保存").clicked() {
                            submit = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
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
            let mut submit = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::unique("edit-server")).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.heading("编辑服务器");
                server_form_ui(ui, &mut form);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("测试连接").clicked() {
                        test_connection(app, &form, ui);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("保存").clicked() {
                            submit = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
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
            let mut submit = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::unique("new-folder")).show(ctx, |ui| {
                ui.set_width(320.0);
                ui.heading("新建文件夹");
                let resp = ui.add(
                    TextEdit::singleline(&mut name_buf)
                        .desired_width(f32::INFINITY)
                        .hint_text("文件夹名称"),
                );
                resp.request_focus();
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    submit = true;
                }
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("创建").clicked() {
                            submit = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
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
            let mut submit = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::unique("move")).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.heading("移动 / 重命名");
                if sources.len() == 1 {
                    ui.label(format!(
                        "输入「{}」的新路径。以 / 开头表示从根目录算起。",
                        name
                    ));
                } else {
                    ui.label(format!(
                        "输入目标文件夹，{} 个项目将移动到该文件夹下。",
                        sources.len()
                    ));
                }
                ui.label(RichText::new(format!("当前目录：{cwd}")).small().weak());
                let resp = ui.add(
                    TextEdit::singleline(&mut name_buf)
                        .desired_width(f32::INFINITY)
                        .hint_text(if sources.len() == 1 {
                            "新名称或 /绝对/路径"
                        } else {
                            "目标文件夹名称或 /绝对/路径"
                        }),
                );
                resp.request_focus();
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    submit = true;
                }
                ui.checkbox(&mut overwrite_buf, "目标已存在时覆盖");
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("移动").clicked() {
                            submit = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
            if submit {
                let trimmed = name_buf.trim();
                if !trimmed.is_empty() {
                    app.submit_move(sources, resolve_move_target(&cwd, trimmed), overwrite_buf);
                    app.dialogs = Dialogs::None;
                } else {
                    app.dialogs = Dialogs::Move {
                        sources,
                        name: name_buf,
                        cwd,
                        overwrite: overwrite_buf,
                    };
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
        Dialogs::Rename { path, name } => {
            let mut name_buf = name.clone();
            let path = path.clone();
            let mut submit = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::unique("rename")).show(ctx, |ui| {
                ui.set_width(320.0);
                ui.heading("重命名");
                let resp = ui.add(
                    TextEdit::singleline(&mut name_buf)
                        .desired_width(f32::INFINITY),
                );
                resp.request_focus();
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    submit = true;
                }
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("确定").clicked() {
                            submit = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
            if submit && !name_buf.trim().is_empty() && name_buf != path.name().unwrap_or("") {
                let to = path.with_name(name_buf.trim());
                // dufs's MOVE overwrites the destination without any warning
                // (it ignores `Overwrite: F`), so a rename onto an existing
                // name needs an explicit confirmation from the user.
                let taken = app
                    .servers
                    .get(app.active)
                    .is_some_and(|s| s.entries.iter().any(|e| e.path == to));
                let pairs = vec![(path, to)];
                if taken {
                    app.dialogs = Dialogs::ConfirmMoveOverwrite {
                        pairs,
                        taken: vec![name_buf.trim().to_owned()],
                    };
                } else {
                    app.worker.send(Cmd::MoveTo {
                        server: app.active,
                        pairs,
                        overwrite: false,
                    });
                    app.dialogs = Dialogs::None;
                }
            } else if cancel || submit {
                app.dialogs = Dialogs::None;
            } else {
                app.dialogs = Dialogs::Rename {
                    path,
                    name: name_buf,
                };
            }
        }
        Dialogs::ConfirmDelete { paths } => {
            let paths = paths.clone();
            let mut confirm = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::unique("confirm-delete")).show(ctx, |ui| {
                ui.set_width(400.0);
                ui.heading("确认删除");
                ui.label(format!("将删除 {} 个项目：", paths.len()));
                for p in paths.iter().take(10) {
                    ui.label(RichText::new(format!("  {p}")).monospace());
                }
                if paths.len() > 10 {
                    ui.label(RichText::new(format!("  …还有 {} 个", paths.len() - 10)).weak());
                }
                ui.add_space(6.0);
                ui.label(RichText::new("服务器端删除不可恢复。").weak());
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("删除").clicked() {
                            confirm = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
            if confirm {
                app.worker.send(Cmd::Delete {
                    server: app.active,
                    paths,
                });
                app.dialogs = Dialogs::None;
            } else if cancel {
                app.dialogs = Dialogs::None;
            }
        }
        Dialogs::ConfirmMoveOverwrite { pairs, taken } => {
            let pairs = pairs.clone();
            let taken = taken.clone();
            let mut yes = false;
            let mut no = false;
            egui::Modal::new(egui::Id::unique("confirm-move-overwrite")).show(ctx, |ui| {
                ui.set_width(400.0);
                ui.heading("目标已存在");
                ui.label(format!("{} 个同名项目已存在，要覆盖吗？", taken.len()));
                for name in taken.iter().take(10) {
                    ui.label(RichText::new(format!("  {name}")).monospace());
                }
                ui.add_space(6.0);
                ui.label(RichText::new("覆盖后原有内容会被替换。").weak());
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("覆盖").clicked() {
                            yes = true;
                        }
                        if ui.button("取消").clicked() {
                            no = true;
                        }
                    });
                });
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
            let mut yes = false;
            let mut no = false;
            egui::Modal::new(egui::Id::unique("confirm-upload-overwrite")).show(ctx, |ui| {
                ui.heading("远端已存在同名文件");
                ui.label(format!("{} 已存在，要覆盖吗？", remote.name().unwrap_or_default()));
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("覆盖").clicked() {
                            yes = true;
                        }
                        if ui.button("取消").clicked() {
                            no = true;
                        }
                    });
                });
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
                    ui.label("名称");
                    ui.add(
                        TextEdit::singleline(&mut form.name)
                            .hint_text("留空则使用地址，例如 192.168.1.20:5000"),
                    )
                    .on_hover_text("别名，仅显示用；留空时自动使用服务器地址");
                    ui.end_row();

                    ui.label("地址");
                    ui.text_edit_singleline(&mut form.base_url);
                    ui.end_row();

                    ui.label("路径前缀");
                    ui.text_edit_singleline(&mut form.path_prefix)
                        .on_hover_text("对应 dufs 的 --path-prefix，只填 files 这样的值，不要带斜杠");
                    ui.end_row();

                    ui.label("用户名");
                    ui.text_edit_singleline(&mut form.username);
                    ui.end_row();

                    ui.label("密码");
                    ui.add(TextEdit::singleline(&mut form.password).password(true));
                    ui.end_row();

                    ui.label("");
                    ui.checkbox(
                        &mut form.save_password,
                        &format!("记住密码（{}）", crate::secrets::store_label()),
                    );
                    ui.end_row();

                    ui.label("");
                    ui.checkbox(&mut form.skip_tls_verify, "跳过 HTTPS 证书校验（自签证书）");
                    ui.end_row();

                    ui.label("");
                    ui.checkbox(&mut form.use_proxy, "使用系统代理（局域网通常关闭）");
                    ui.end_row();
                });
        });
}

fn test_connection(app: &mut App, form: &ServerForm, _ui: &mut Ui) {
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
                format!(
                    "连接成功：可上传={}，可删除={}，可搜索={}",
                    listing.allow_upload, listing.allow_delete, listing.allow_search
                ),
                false,
            );
        }
        Some(_) => app.set_status("服务器可达，但根目录不存在", true),
        None => app.set_status("连接失败：地址不可达或凭据错误", true),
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
        }
    }
}

/// Rows the caller may want in the table for a test; kept here so the module
/// compiles standalone in unit tests.
#[cfg(test)]
mod tests {
    use super::*;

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
