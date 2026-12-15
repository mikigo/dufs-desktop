//! Per-server state and the tree/table model the UI renders.
//!
//! Each server keeps its own navigation history, expanded folders and cached
//! listings, so switching servers is instant and does not refetch.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::api::Listing;
use crate::config::ServerConfig;
use crate::remote_path::RemotePath;
use crate::worker::{DirResult, ReqId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnStatus {
    #[default]
    Disconnected,
    Connecting,
    Ready,
    Failed,
}

/// One node in the left-hand folder tree.
#[derive(Debug, Default, Clone)]
pub struct TreeNode {
    pub name: String,
    pub path: RemotePath,
    /// `None` means "not loaded yet", `Some(vec![])` means "loaded, empty".
    pub children: Option<Vec<TreeNode>>,
    pub expanded: bool,
    pub loading: bool,
    /// Set when the server tells us the folder changed elsewhere.
    pub stale: bool,
}

/// One row in the right-hand listing.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub path: RemotePath,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: i64,
}

impl Entry {
    fn from_item(parent: &RemotePath, item: &crate::api::PathItem) -> Self {
        Self {
            name: item.name.clone(),
            path: parent.join(&item.name),
            is_dir: item.path_type.is_dir(),
            size: item.size,
            mtime: item.mtime,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Mtime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    pub order: SortOrder,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            key: SortKey::Name,
            order: SortOrder::Asc,
        }
    }
}

impl Sort {
    pub fn toggle(&mut self, key: SortKey) {
        if self.key == key {
            self.order = match self.order {
                SortOrder::Asc => SortOrder::Desc,
                SortOrder::Desc => SortOrder::Asc,
            };
        } else {
            self.key = key;
            self.order = SortOrder::Asc;
        }
    }
}

/// Result of a recursive search, flattened for the table.
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub entry: Entry,
    /// Path relative to the search root, for display.
    pub rel: String,
}

#[derive(Debug, Default)]
pub struct ServerState {
    pub config: ServerConfig,
    pub status: ConnStatus,
    pub error: Option<String>,
    pub user: Option<String>,
    pub allow_upload: bool,
    pub allow_delete: bool,
    pub allow_search: bool,
    pub allow_archive: bool,
    /// Whether the server requires a login (dufs's `auth` flag).
    pub auth_required: bool,

    pub cwd: RemotePath,
    pub history: Vec<RemotePath>,
    pub history_idx: usize,
    pub entries: Vec<Entry>,
    pub listing_loading: bool,

    /// Latest listing request; responses with a lower id are discarded.
    pub list_req: ReqId,
    pub search_req: ReqId,
    pub search_query: String,
    pub search_results: Option<Vec<SearchHit>>,
    pub search_loading: bool,

    pub tree_root: Vec<TreeNode>,
    /// Selected rows in the listing, by path.
    pub selection: HashSet<RemotePath>,
    pub anchor: Option<RemotePath>,
    pub sort: Sort,
}

impl ServerState {
    pub fn new(config: ServerConfig) -> Self {
        Self {
            config,
            cwd: RemotePath::root(),
            history: vec![RemotePath::root()],
            ..Default::default()
        }
    }

    pub fn is_ready(&self) -> bool {
        self.status == ConnStatus::Ready
    }

    /// Whether the current folder is off-limits for delete and move.
    ///
    /// Checked at the folder rather than per row: the only protected tree is
    /// `/backup`, so browsing it should present a read-only view.
    pub fn cwd_is_protected(&self) -> bool {
        crate::config::is_protected(&self.cwd)
    }

    /// Whether the current selection contains anything protected.
    pub fn selection_is_protected(&self) -> bool {
        self.selection.iter().any(crate::config::is_protected)
    }

    /// Replace the current listing from a worker result, ignoring stale
    /// responses so fast back/forward clicks cannot show an older directory.
    pub fn apply_listing(&mut self, req: ReqId, result: Result<DirResult, crate::api::ApiError>) -> bool {
        if req < self.list_req {
            return false;
        }
        self.listing_loading = false;
        match result {
            Ok(dir) => {
                self.entries = dir
                    .listing
                    .paths
                    .iter()
                    .map(|item| Entry::from_item(&dir.path, item))
                    .collect();
                self.allow_upload = dir.listing.allow_upload;
                self.allow_delete = dir.listing.allow_delete;
                self.allow_search = dir.listing.allow_search;
                self.allow_archive = dir.listing.allow_archive;
                self.auth_required = dir.listing.auth;
                self.user = dir.listing.user.clone().or(self.user.take());
                self.sort_entries();
                true
            }
            Err(e) => {
                self.error = Some(e.to_string());
                false
            }
        }
    }

    pub fn sort_entries(&mut self) {
        let dir_first = |a: &Entry, b: &Entry| b.is_dir.cmp(&a.is_dir);
        let asc = self.sort.order == SortOrder::Asc;
        self.entries.sort_by(|a, b| {
            dir_first(a, b).then_with(|| {
                let ord = match self.sort.key {
                    SortKey::Name => natural_cmp(&a.name, &b.name),
                    SortKey::Size => a.size.cmp(&b.size),
                    SortKey::Mtime => a.mtime.cmp(&b.mtime),
                };
                if asc { ord } else { ord.reverse() }
            })
        });
    }

    /// Navigate, pushing onto the history stack unless this is a back/forward
    /// move (`push == false`).
    pub fn navigate(&mut self, path: RemotePath, push: bool) {
        if push {
            self.history.truncate(self.history_idx + 1);
            self.history.push(path.clone());
            self.history_idx = self.history.len() - 1;
        }
        self.cwd = path;
        self.selection.clear();
        self.anchor = None;
        self.search_results = None;
        self.search_query.clear();
    }

    pub fn go_back(&mut self) -> Option<RemotePath> {
        if self.history_idx == 0 {
            return None;
        }
        self.history_idx -= 1;
        Some(self.history[self.history_idx].clone())
    }

    pub fn go_forward(&mut self) -> Option<RemotePath> {
        if self.history_idx + 1 >= self.history.len() {
            return None;
        }
        self.history_idx += 1;
        Some(self.history[self.history_idx].clone())
    }

    /// Apply a clicked row, honouring Ctrl (toggle) and Shift (range).
    pub fn click_row(&mut self, path: &RemotePath, ctrl: bool, shift: bool) {
        if ctrl {
            if !self.selection.remove(path) {
                self.selection.insert(path.clone());
            }
            self.anchor = Some(path.clone());
            return;
        }
        if shift
            && let Some(anchor) = &self.anchor
        {
            let pos = |p: &RemotePath| self.entries.iter().position(|e| &e.path == p);
            if let (Some(a), Some(b)) = (pos(anchor), pos(path)) {
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                self.selection = self.entries[lo..=hi].iter().map(|e| e.path.clone()).collect();
                return;
            }
        }
        self.selection.clear();
        self.selection.insert(path.clone());
        self.anchor = Some(path.clone());
    }

    /// Keep exactly one entry selected, e.g. after navigating into a folder.
    pub fn select_only(&mut self, path: RemotePath) {
        self.selection.clear();
        self.selection.insert(path.clone());
        self.anchor = Some(path);
    }

    /// Apply a rubber-band selection.
    ///
    /// `hits` are the entries the band currently covers; with `additive` the
    /// band is unioned with the selection that existed when the gesture
    /// started (`base`), so Ctrl/Shift + drag extends rather than replaces.
    /// With several hits the anchor follows the first one in listing order,
    /// so a following Shift+click continues from a sensible place.
    pub fn marquee_select(&mut self, hits: &[RemotePath], base: &HashSet<RemotePath>, additive: bool) {
        self.selection.clear();
        if additive {
            self.selection.extend(base.iter().cloned());
        }
        self.selection.extend(hits.iter().cloned());
        if let Some(first) = hits.first() {
            self.anchor = Some(first.clone());
        }
    }

    /// Mark cached folders stale after a mutation so the tree reloads them.
    pub fn invalidate(&mut self, dirs: &[RemotePath]) {
        for dir in dirs {
            invalidate_tree(&mut self.tree_root, dir);
            if &self.cwd == dir || self.cwd.ancestors().any(|a| &a == dir) {
                // The visible listing is refetched by the caller.
            }
        }
    }
}

fn invalidate_tree(nodes: &mut [TreeNode], dir: &RemotePath) {
    for node in nodes {
        if &node.path == dir {
            node.stale = true;
        }
        if let Some(children) = &mut node.children {
            invalidate_tree(children, dir);
        }
    }
}

/// Build tree children for a directory from a listing.
pub fn tree_children(dir: &RemotePath, listing: &Listing) -> Vec<TreeNode> {
    let mut out: Vec<TreeNode> = listing
        .paths
        .iter()
        .filter(|p| p.path_type.is_dir())
        .map(|p| TreeNode {
            name: p.name.clone(),
            path: dir.join(&p.name),
            children: None,
            expanded: false,
            loading: false,
            stale: false,
        })
        .collect();
    out.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    out
}

/// Replace a directory's children anywhere in the tree.
pub fn set_tree_children(nodes: &mut [TreeNode], dir: &RemotePath, children: Vec<TreeNode>) -> bool {
    for node in nodes.iter_mut() {
        if &node.path == dir {
            node.children = Some(children);
            node.loading = false;
            node.stale = false;
            return true;
        }
        if let Some(kids) = &mut node.children
            && set_tree_children(kids, dir, children.clone())
        {
            return true;
        }
    }
    false
}

pub fn find_tree_node<'a>(nodes: &'a [TreeNode], path: &RemotePath) -> Option<&'a TreeNode> {
    for node in nodes {
        if &node.path == path {
            return Some(node);
        }
        if let Some(kids) = &node.children
            && let Some(found) = find_tree_node(kids, path)
        {
            return Some(found);
        }
    }
    None
}

/// Case-insensitive natural ordering: `file2` sorts before `file10`, which is
/// what a file manager user expects and what Explorer does.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            // Both exhausted with equal prefixes: case-insensitive equality
            // (e.g. "a" vs "A"). Sorting stays stable, not arbitrary.
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) => {
                if x.is_ascii_digit() && y.is_ascii_digit() {
                    let na = take_number(&mut ai);
                    let nb = take_number(&mut bi);
                    let ord = na.cmp(&nb);
                    if ord != std::cmp::Ordering::Equal {
                        return ord;
                    }
                } else {
                    let lx = x.to_lowercase().next().unwrap_or(x);
                    let ly = y.to_lowercase().next().unwrap_or(y);
                    if lx != ly {
                        return lx.cmp(&ly);
                    }
                    ai.next();
                    bi.next();
                }
            }
        }
    }
}

fn take_number(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> u128 {
    let mut n: u128 = 0;
    while let Some(c) = it.peek().copied() {
        if let Some(d) = c.to_digit(10) {
            n = n.saturating_mul(10).saturating_add(d as u128);
            it.next();
        } else {
            break;
        }
    }
    n
}

/// A folder chosen via "Download folder", whose zip goes to the download dir.
pub fn zip_target(download_dir: &PathBuf, name: &str) -> PathBuf {
    download_dir.join(format!("{name}.zip"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool) -> Entry {
        Entry {
            name: name.into(),
            path: RemotePath::root().join(name),
            is_dir,
            size: 0,
            mtime: 0,
        }
    }

    #[test]
    fn natural_sort_orders_numbers_numerically() {
        assert_eq!(
            natural_cmp("file2", "file10"),
            std::cmp::Ordering::Less
        );
        assert_eq!(natural_cmp("a", "A"), std::cmp::Ordering::Equal);
    }

    #[test]
    fn sorting_puts_directories_first() {
        let mut s = ServerState::new(ServerConfig {
            name: "t".into(),
            base_url: "http://x".into(),
            path_prefix: String::new(),
            username: String::new(),
            save_password: false,
            skip_tls_verify: false,
            use_proxy: false,
            download_dir: PathBuf::from("."),
            upload_backup_dirs: Vec::new(),
        });
        s.entries = vec![entry("z.txt", false), entry("a-dir", true), entry("b.txt", false)];
        s.sort_entries();
        assert_eq!(s.entries[0].name, "a-dir");
        assert_eq!(s.entries[1].name, "b.txt");
    }

    #[test]
    fn shift_click_selects_a_range() {
        let mut s = ServerState::new(ServerConfig {
            name: "t".into(),
            base_url: "http://x".into(),
            path_prefix: String::new(),
            username: String::new(),
            save_password: false,
            skip_tls_verify: false,
            use_proxy: false,
            download_dir: PathBuf::from("."),
            upload_backup_dirs: Vec::new(),
        });
        s.entries = (0..5).map(|i| entry(&format!("f{i}"), false)).collect();
        s.click_row(&s.entries[1].path.clone(), false, false);
        s.click_row(&s.entries[3].path.clone(), false, true);
        assert_eq!(s.selection.len(), 3);
    }

    #[test]
    fn marquee_replaces_or_extends_the_selection() {
        let mut s = ServerState::new(ServerConfig {
            name: "t".into(),
            base_url: "http://x".into(),
            path_prefix: String::new(),
            username: String::new(),
            save_password: false,
            skip_tls_verify: false,
            use_proxy: false,
            download_dir: PathBuf::from("."),
            upload_backup_dirs: Vec::new(),
        });
        s.entries = (0..5).map(|i| entry(&format!("f{i}"), false)).collect();
        let paths: Vec<RemotePath> = s.entries.iter().map(|e| e.path.clone()).collect();

        // A plain drag replaces whatever was selected.
        s.selection = [paths[4].clone()].into_iter().collect();
        s.marquee_select(&[paths[1].clone(), paths[2].clone()], &HashSet::new(), false);
        assert_eq!(s.selection.len(), 2);
        assert!(!s.selection.contains(&paths[4]));
        assert_eq!(s.anchor.as_ref(), Some(&paths[1]));

        // An additive drag keeps the selection it started with.
        let base: HashSet<RemotePath> = [paths[0].clone()].into_iter().collect();
        s.marquee_select(&[paths[3].clone()], &base, true);
        assert_eq!(s.selection.len(), 2);
        assert!(s.selection.contains(&paths[0]));
        assert!(s.selection.contains(&paths[3]));

        // Empty hits clear everything in replace mode, and leave the anchor
        // alone in additive mode (there is nothing new to anchor on).
        s.marquee_select(&[], &base, true);
        assert_eq!(s.selection.len(), 1);
        s.marquee_select(&[], &HashSet::new(), false);
        assert!(s.selection.is_empty());
    }

    #[test]
    fn history_back_and_forward() {
        let mut s = ServerState::new(ServerConfig {
            name: "t".into(),
            base_url: "http://x".into(),
            path_prefix: String::new(),
            username: String::new(),
            save_password: false,
            skip_tls_verify: false,
            use_proxy: false,
            download_dir: PathBuf::from("."),
            upload_backup_dirs: Vec::new(),
        });
        s.navigate(RemotePath::parse("/a"), true);
        s.navigate(RemotePath::parse("/a/b"), true);
        assert_eq!(s.go_back().unwrap().to_string(), "/a");
        assert_eq!(s.go_forward().unwrap().to_string(), "/a/b");
        // Navigating after going back truncates the forward history.
        s.go_back();
        s.navigate(RemotePath::parse("/c"), true);
        assert!(s.go_forward().is_none());
    }
}
