//! Passwords in the OS credential store, never in the config file.
//!
//! Every function degrades to `None` on failure: a machine where the OS
//! credential store is unavailable should still let the user type a password
//! for the session, it just cannot remember it.

use crate::config::ServerConfig;

const SERVICE: &str = "dufs-desktop";

/// Name of the native credential store, for the settings UI.
pub fn store_label() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows 凭据管理器"
    } else if cfg!(target_os = "macos") {
        "macOS 钥匙串"
    } else {
        "系统密钥环"
    }
}

pub fn load(server: &ServerConfig) -> Option<String> {
    let entry = keyring::Entry::new(SERVICE, &server.credential_key()).ok()?;
    entry.get_password().ok()
}

pub fn store(server: &ServerConfig, password: &str) -> bool {
    let Ok(entry) = keyring::Entry::new(SERVICE, &server.credential_key()) else {
        return false;
    };
    entry.set_password(password).is_ok()
}

pub fn forget(server: &ServerConfig) {
    if let Ok(entry) = keyring::Entry::new(SERVICE, &server.credential_key()) {
        let _ = entry.delete_credential();
    }
}
