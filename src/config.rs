//! Persisted user settings.
//!
//! Kept deliberately dumb: one JSON file under the platform config dir, no
//! migration machinery yet. Anything that must not be written to disk
//! (passwords) is referenced here only by a `save_password` flag and lives in
//! the OS credential store.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
}

fn default_theme() -> String {
    "system".into()
}

fn default_view() -> String {
    "list".into()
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
        }
    }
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
    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::path() else {
            return Err(std::io::Error::other("no config directory"));
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Write then rename so a crash mid-write cannot truncate the config.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &path)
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
            },
            temp_dir: String::new(),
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
}
