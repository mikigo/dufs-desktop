//! Persisted user settings.
//!
//! Kept deliberately dumb: one JSON file under the platform config dir, no
//! migration machinery yet. Anything that must not be written to disk
//! (passwords) is referenced here only by a `save_password` flag and lives in
//! the OS credential store.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::remote_path::RemotePath;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub servers: Vec<ServerConfig>,
    #[serde(default)]
    pub ui: UiConfig,
    /// Where double-clicked files are staged before being handed to the OS.
    /// Empty means "use the default", so moving the home directory or
    /// upgrading an old config behaves sensibly.
    #[serde(default)]
    pub temp_dir: String,
    /// Periodic cleanup of the staging directory above.
    #[serde(default)]
    pub temp_cleanup: TempCleanup,
}

/// Automatic deletion of old files in the staging directory.
///
/// Off by default: deleting files the user may still be working with is a
/// destructive enough default that it should be opt-in.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempCleanup {
    #[serde(default)]
    pub enabled: bool,
    /// Files not modified for this many days are removed. `0` is treated as
    /// "keep forever" rather than "delete everything".
    #[serde(default = "default_cleanup_days")]
    pub days: u32,
}

impl Default for TempCleanup {
    fn default() -> Self {
        Self {
            enabled: false,
            days: default_cleanup_days(),
        }
    }
}

fn default_cleanup_days() -> u32 {
    7
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub name: String,
    /// Scheme + host + optional port, e.g. `http://192.168.1.20:5000`.
    /// No trailing slash, no path prefix.
    pub base_url: String,
    /// dufs `--path-prefix`, without a leading or trailing slash. Must be
    /// empty or something like `files`; dufs rejects `/files` with 400.
    #[serde(default)]
    pub path_prefix: String,
    #[serde(default)]
    pub username: String,
    /// Whether the password is in the credential store under this server's
    /// name. The password itself is never serialised.
    #[serde(default)]
    pub save_password: bool,
    #[serde(default)]
    pub skip_tls_verify: bool,
    /// Off by default: reqwest otherwise inherits the system proxy, which
    /// breaks connections to LAN addresses on machines with a corporate proxy.
    #[serde(default)]
    pub use_proxy: bool,
    #[serde(default = "default_download_dir")]
    pub download_dir: PathBuf,
    /// Remote folders whose uploads get a server-side backup when the target
    /// name already exists. Empty means no backups anywhere.
    ///
    /// A path here covers itself and everything below it; uploads elsewhere
    /// are unaffected.
    #[serde(default)]
    pub upload_backup_dirs: Vec<String>,
}

fn default_download_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|d| d.download_dir().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    /// `dark`, `light` or `system`.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Right-hand pane: `list` or `icons`.
    #[serde(default = "default_view")]
    pub view: String,
    /// Folder-tree width in points; 0 means "use the built-in default".
    #[serde(default)]
    pub sidebar_width: f32,
    /// `en` or `zh`. English is the default, so a config that predates this
    /// field keeps the old English-first behaviour.
    #[serde(default = "default_language")]
    pub language: String,
}

fn default_theme() -> String {
    "system".into()
}

fn default_view() -> String {
    "list".into()
}

fn default_language() -> String {
    "en".into()
}

/// Default staging directory for opened files: `~/.dufs-desktop`.
pub fn default_temp_dir() -> PathBuf {
    directories::BaseDirs::new()
        .map(|d| d.home_dir().join(".dufs-desktop"))
        .unwrap_or_else(|| PathBuf::from(".dufs-desktop"))
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            view: default_view(),
            sidebar_width: 0.0,
            language: default_language(),
        }
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            base_url: String::new(),
            path_prefix: String::new(),
            username: String::new(),
            save_password: false,
            skip_tls_verify: false,
            use_proxy: false,
            download_dir: default_download_dir(),
            upload_backup_dirs: Vec::new(),
        }
    }
}

/// Compact UTC timestamp for backup file names, e.g. `20261214-153045`.
///
/// Hand-rolled from the same civil-date algorithm the table uses, so no date
/// library is needed. Seconds are included so two overwrites in the same
/// session cannot silently back up onto each other.
pub fn timestamp_suffix() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = crate::theme::civil_from_days(days as i64);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Root under which backups of overwritten uploads are kept.
pub const BACKUP_ROOT: &str = "backup";

/// Where a backup of `target` goes: `/backup` plus the original path, with
/// a takeover-proof timestamp inserted before the extension.
///
/// `stamp` is supplied by the caller so this stays a pure function and its
/// formatting is testable; the worker passes a compact UTC timestamp.
pub fn backup_target(target: &RemotePath, stamp: &str) -> Option<RemotePath> {
    let name = target.name()?;
    let parent = target.parent()?;
    let (stem, ext) = match name.rfind('.') {
        // A leading dot means a hidden file, not an extension (".bashrc").
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let renamed = format!("{stem}-{stamp}{ext}");
    let mut out = RemotePath::root().join(BACKUP_ROOT);
    for seg in parent.segments() {
        out = out.join(seg);
    }
    Some(out.join(&renamed))
}

/// Parsed, deduplicated backup roots. Blank entries and `/` are dropped:
/// backing up the whole share is never intended and would match every upload.
pub fn backup_roots(raw: &[String]) -> Vec<RemotePath> {
    let mut out: Vec<RemotePath> = Vec::new();
    for entry in raw {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        // A bare name like `photos` is a top-level folder; `/photos/` means
        // the same thing.
        let path = RemotePath::parse(trimmed);
        if path.is_root() || out.contains(&path) {
            continue;
        }
        out.push(path);
    }
    out
}

/// Paths under the backup root are read-only from the app's point of view.
///
/// Backups are the only copy of files the app overwrote, so deleting or
/// moving them through the same UI that produced them would defeat the
/// feature. The server may still allow both; this is a client-side guard.
pub fn is_protected(path: &RemotePath) -> bool {
    let root = RemotePath::root().join(BACKUP_ROOT);
    path == &root || path.ancestors().any(|a| a == root)
}

/// Whether an upload landing on `target` should be backed up first.
pub fn backup_applies_to(raw: &[String], target: &RemotePath) -> bool {
    if target.is_root() {
        return false;
    }
    backup_roots(raw)
        .iter()
        .any(|root| target == root || target.ancestors().any(|a| &a == root))
}

impl ServerConfig {
    /// Origin plus prefix, used to build every request URL.
    ///
    /// dufs's `--path-prefix` must be written without slashes (a leading
    /// slash is rejected with 400), so joining is `base` + `/` + prefix.
    pub fn api_base(&self) -> String {
        let base = self.base_url.trim_end_matches('/');
        let prefix = self.path_prefix.trim_matches('/');
        if prefix.is_empty() {
            base.to_owned()
        } else {
            format!("{base}/{prefix}")
        }
    }

    /// Where the password is stored in the OS credential store.
    pub fn credential_key(&self) -> String {
        format!("{}::{}", self.base_url, self.username)
    }

    /// Public URL for a file or folder, for "copy link".
    ///
    /// Same shape the client itself requests: the path prefix is already part
    /// of [`Self::api_base`], and every segment is percent-encoded. Folders
    /// keep the trailing slash dufs expects when it renders an index.
    pub fn link_for(&self, path: &RemotePath, is_dir: bool) -> String {
        let base = self.api_base();
        if is_dir {
            format!("{base}{}", path.to_url_path())
        } else {
            format!("{base}{}", path.to_file_url_path())
        }
    }

    /// Name shown in the picker and the tree root: the user's alias when set,
    /// otherwise `host[:port]` parsed from the address.
    pub fn display_name(&self) -> String {
        let alias = self.name.trim();
        if !alias.is_empty() {
            return alias.to_owned();
        }
        host_port(&self.base_url).unwrap_or_else(|| self.base_url.clone())
    }
}

/// Extract `host[:port]` from a URL-ish string, without pulling in `url`.
///
/// Handles `http://host:port/prefix`, `host:port`, and bracketed IPv6.
fn host_port(base: &str) -> Option<String> {
    let rest = base.split_once("://").map(|(_, r)| r).unwrap_or(base);
    let authority = rest.split('/').next()?;
    // Drop credentials, if any slipped in (`user:pass@host`).
    let authority = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    if authority.is_empty() {
        return None;
    }
    Some(authority.to_owned())
}

/// Expand a leading `~` to the user's home directory.
///
/// Windows users rarely type `~`, but it is cheap to support and makes a
/// copied config from a shell work unchanged.
fn expand_tilde(raw: &str) -> PathBuf {
    let rest = raw
        .strip_prefix("~/")
        .or_else(|| raw.strip_prefix("~\\"));
    match (rest, directories::BaseDirs::new()) {
        (Some(rest), Some(base)) => base.home_dir().join(rest),
        (None, _) => PathBuf::from(raw),
        (Some(rest), None) => PathBuf::from(rest),
    }
}

impl Config {
    /// `%APPDATA%\dufs-desktop\config.json`.
    ///
    /// Built from `BaseDirs` rather than `ProjectDirs`: `ProjectDirs::from`
    /// with an empty organization on Windows appends a `config` subdirectory,
    /// which would put the file at `...\dufs-desktop\config\config.json`.
    pub fn path() -> Option<PathBuf> {
        directories::BaseDirs::new().map(|d| {
            d.config_dir()
                .join("dufs-desktop")
                .join("config.json")
        })
    }

    /// Directory double-clicked files are staged in. Falls back to
    /// [`default_temp_dir`] when unset, and expands a leading `~`.
    pub fn temp_dir(&self) -> PathBuf {
        let raw = self.temp_dir.trim();
        if raw.is_empty() {
            return default_temp_dir();
        }
        expand_tilde(raw)
    }

    /// Load, falling back to defaults for a missing or unparsable file.
    ///
    /// A corrupt config should not stop the app from starting: the user can
    /// still add servers again from the UI, which is better than a blank
    /// window with no explanation.
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Write the config, creating the directory if needed.
    ///
    /// The error carries the path it failed on: "Access denied" on its own
    /// gives the user no way to tell which file or directory is involved,
    /// and a read-only or sandboxed install is by far the likeliest cause.
    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::path() else {
            return Err(std::io::Error::other("no config directory"));
        };
        let fail = |e: std::io::Error| {
            std::io::Error::new(e.kind(), format!("{}: {e}", path.display()))
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(fail)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Write then rename so a crash mid-write cannot truncate the config.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(fail)?;
        std::fs::rename(&tmp, &path).map_err(fail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(prefix: &str) -> ServerConfig {
        ServerConfig {
            name: "t".into(),
            base_url: "http://host:5000/".into(),
            path_prefix: prefix.into(),
            username: String::new(),
            save_password: false,
            skip_tls_verify: false,
            use_proxy: false,
            download_dir: PathBuf::from("."),
            upload_backup_dirs: Vec::new(),
        }
    }

    #[test]
    fn api_base_joins_prefix_without_double_slash() {
        assert_eq!(server("").api_base(), "http://host:5000");
        assert_eq!(server("files").api_base(), "http://host:5000/files");
        // Users will paste prefixes with slashes; normalise rather than fail.
        assert_eq!(server("/files/").api_base(), "http://host:5000/files");
    }

    #[test]
    fn link_for_is_a_pasteable_url() {
        let mut s = server("files");
        s.base_url = "https://host:5000/".into();
        // The prefix is part of the URL and the path is percent-encoded, so the
        // link works in a browser exactly as the client requests it.
        assert_eq!(
            s.link_for(&RemotePath::parse("/photos/中文 1.jpg"), false),
            "https://host:5000/files/photos/%E4%B8%AD%E6%96%87%201.jpg"
        );
        // Folders keep the trailing slash dufs expects for its index page.
        assert_eq!(
            s.link_for(&RemotePath::parse("/photos"), true),
            "https://host:5000/files/photos/"
        );
        assert_eq!(
            s.link_for(&RemotePath::root(), true),
            "https://host:5000/files/"
        );
        // Without a prefix the base is used as-is.
        let mut plain = server("");
        plain.base_url = "http://192.168.1.20:5000".into();
        assert_eq!(
            plain.link_for(&RemotePath::parse("/a.txt"), false),
            "http://192.168.1.20:5000/a.txt"
        );
    }

    #[test]
    fn display_name_prefers_alias_then_host() {
        let mut s = server("");
        s.name = String::new();
        s.base_url = "http://192.168.1.20:5000".into();
        assert_eq!(s.display_name(), "192.168.1.20:5000");

        s.name = "家里的 NAS".into();
        assert_eq!(s.display_name(), "家里的 NAS");

        // Whitespace-only alias counts as unset.
        s.name = "   ".into();
        assert_eq!(s.display_name(), "192.168.1.20:5000");
    }

    #[test]
    fn host_port_handles_common_shapes() {
        assert_eq!(host_port("http://host:5000").as_deref(), Some("host:5000"));
        assert_eq!(
            host_port("https://files.example.com").as_deref(),
            Some("files.example.com")
        );
        assert_eq!(host_port("host:8000/prefix").as_deref(), Some("host:8000"));
        assert_eq!(
            host_port("http://user:pw@1.2.3.4:9").as_deref(),
            Some("1.2.3.4:9")
        );
        assert_eq!(host_port("http://[::1]:5000/x").as_deref(), Some("[::1]:5000"));
        assert_eq!(host_port(""), None);
    }

    #[test]
    fn credential_key_survives_empty_alias() {
        // Two servers with no alias must not share a key just because both
        // names are empty.
        let mut a = server("");
        let mut b = server("");
        a.name.clear();
        b.name.clear();
        a.base_url = "http://a".into();
        b.base_url = "http://b".into();
        assert_ne!(a.credential_key(), b.credential_key());
    }

    #[test]
    fn temp_dir_defaults_when_unset() {
        let cfg = Config::default();
        assert_eq!(cfg.temp_dir(), default_temp_dir());
        assert!(default_temp_dir().ends_with(".dufs-desktop"));
    }

    #[test]
    fn temp_dir_honours_user_setting_and_tilde() {
        let mut cfg = Config::default();
        cfg.temp_dir = "D:/staging".into();
        assert_eq!(cfg.temp_dir(), PathBuf::from("D:/staging"));

        // A leading ~ expands to the home directory.
        cfg.temp_dir = "~/my-cache".into();
        let expected = directories::BaseDirs::new()
            .map(|d| d.home_dir().join("my-cache"));
        if let Some(expected) = expected {
            assert_eq!(cfg.temp_dir(), expected);
        }
    }

    #[test]
    fn temp_dir_trims_whitespace() {
        let mut cfg = Config::default();
        cfg.temp_dir = "   ".into();
        assert_eq!(cfg.temp_dir(), default_temp_dir());
    }

    #[test]
    fn config_roundtrips_through_json() {
        let cfg = Config {
            servers: vec![server("files")],
            ui: UiConfig::default(),
            temp_dir: String::new(),
            temp_cleanup: TempCleanup::default(),
        };
        let text = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.servers[0].path_prefix, "files");
        // The password itself must never reach the file. Check the parsed
        // object rather than the raw text: `save_password` legitimately
        // contains the substring "password".
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let server = &value["servers"][0];
        assert!(server.get("password").is_none());
        assert_eq!(server["save_password"], false);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let cfg: Config =
            serde_json::from_str(r#"{"servers":[{"name":"a","base_url":"http://x"}]}"#).unwrap();
        assert_eq!(cfg.ui.theme, "system");
        assert_eq!(cfg.servers[0].path_prefix, "");
        assert!(!cfg.servers[0].use_proxy);
    }

    #[test]
    fn ui_view_and_sidebar_survive_a_roundtrip() {
        let cfg = Config {
            servers: Vec::new(),
            ui: UiConfig {
                theme: "dark".into(),
                view: "icons".into(),
                sidebar_width: 312.5,
                language: "zh".into(),
            },
            temp_dir: String::new(),
            temp_cleanup: TempCleanup::default(),
        };
        let text = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.ui.view, "icons");
        assert_eq!(back.ui.sidebar_width, 312.5);
    }

    #[test]
    fn ui_defaults_fill_in_for_older_configs() {
        // A config written before `view`/`sidebar_width` existed must still
        // load, with the list view and the built-in sidebar width.
        let cfg: Config = serde_json::from_str(r#"{"ui":{"theme":"light"}}"#).unwrap();
        assert_eq!(cfg.ui.theme, "light");
        assert_eq!(cfg.ui.view, "list");
        assert_eq!(cfg.ui.sidebar_width, 0.0);
    }

    #[test]
    fn backup_target_mirrors_the_original_path() {
        let target = RemotePath::parse("/photos/2024/a.txt");
        assert_eq!(
            backup_target(&target, "20261214-153045")
                .unwrap()
                .to_string(),
            "/backup/photos/2024/a-20261214-153045.txt"
        );
        // No extension: the stamp goes at the end.
        let bare = RemotePath::parse("/photos/README");
        assert_eq!(
            backup_target(&bare, "s").unwrap().to_string(),
            "/backup/photos/README-s"
        );
        // A dotted name without an extension must not lose its dot.
        let hidden = RemotePath::parse("/photos/.bashrc");
        assert_eq!(
            backup_target(&hidden, "s").unwrap().to_string(),
            "/backup/photos/.bashrc-s"
        );
        // The root itself has no name to back up.
        assert!(backup_target(&RemotePath::root(), "s").is_none());
    }

    #[test]
    fn the_backup_tree_is_protected() {
        assert!(is_protected(&RemotePath::parse("/backup")));
        assert!(is_protected(&RemotePath::parse("/backup/photos/a.txt")));
        assert!(is_protected(&RemotePath::parse("/backup/deep/x")));
        // A name that merely starts with the same letters is not protected.
        assert!(!is_protected(&RemotePath::parse("/backups/a.txt")));
        assert!(!is_protected(&RemotePath::parse("/photos/a.txt")));
        assert!(!is_protected(&RemotePath::root()));
    }

    #[test]
    fn backup_applies_only_under_configured_folders() {
        let mut s = server("");
        s.upload_backup_dirs = vec!["/photos".into(), " folder1 ".into(), "".into(), "/".into()];

        let covered = |p: &str| backup_applies_to(&s.upload_backup_dirs, &RemotePath::parse(p));
        assert!(covered("/photos/a.txt"));
        assert!(covered("/photos/deep/a.txt"));
        // The configured folder itself is covered too.
        assert!(covered("/photos"));
        // A bare name is a top-level folder.
        assert!(covered("/folder1/a.txt"));
        // A prefix that is not a path component does not match.
        assert!(!covered("/photos2/a.txt"));
        assert!(!covered("/elsewhere/a.txt"));
        // "/" was dropped, so the root is never backed up wholesale.
        assert!(!covered("/anything/a.txt"));
        // Duplicates collapse.
        s.upload_backup_dirs = vec!["/a".into(), "/a/".into()];
        assert_eq!(backup_roots(&s.upload_backup_dirs).len(), 1);
    }

    #[test]
    fn timestamp_suffix_has_the_expected_shape() {
        let stamp = timestamp_suffix();
        assert_eq!(stamp.len(), "20261214-153045".len(), "{stamp}");
        let (date, time) = stamp.split_once('-').expect("date-time split");
        assert_eq!(date.len(), 8);
        assert_eq!(time.len(), 6);
        assert!(date.chars().all(|c| c.is_ascii_digit()));
        assert!(time.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn temp_cleanup_defaults_are_off_with_a_sane_age() {
        // Cleanup deletes files, so a config that predates the field must
        // not silently start deleting.
        let cfg: Config = serde_json::from_str(r#"{"servers":[]}"#).unwrap();
        assert!(!cfg.temp_cleanup.enabled);
        assert_eq!(cfg.temp_cleanup.days, 7);
    }

    #[test]
    fn temp_cleanup_survives_a_roundtrip() {
        let cfg = Config {
            temp_cleanup: TempCleanup {
                enabled: true,
                days: 30,
            },
            ..Config::default()
        };
        let back: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(back.temp_cleanup, cfg.temp_cleanup);
    }
}
