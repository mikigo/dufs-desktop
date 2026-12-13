//! Thin wrappers over the platform's file-opening and reveal commands.

use std::path::Path;

/// Open a path with the system default handler, the same way a file manager's
/// "Open" does.
///
/// On Windows this uses `ShellExecuteW` rather than `start` so we get a real
/// error code back when no handler is registered (a file type with no
/// association); other platforms use `open` / `xdg-open`.
#[cfg(target_os = "windows")]
pub fn open_path(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    let verb = wide(std::ffi::OsStr::new("open"));
    let file = wide(path.as_os_str());
    // SAFETY: all pointers are valid, null-terminated wide strings, and the
    // out parameter is unused (we only look at the return value).
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;

    // ShellExecuteW reports values <= 32 as failure codes.
    if rc <= 32 {
        return Err(format!("ShellExecute 返回 {rc}（可能没有关联的打开方式）"));
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn open_path(path: &Path) -> Result<(), String> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Show a file (or folder) in the system file manager, selecting the file
/// when given one.
///
/// - Windows: `explorer /select,` — the same thing Explorer's "Show in
///   folder" does. It cannot report failure, so a spawn error is all we can
///   surface.
/// - macOS: `open -R <file>` reveals *and* selects the file in Finder.
/// - Linux: `xdg-open` on the parent directory. Most file managers have no
///   portable "reveal and select" entry point, so this opens the folder.
#[cfg(target_os = "windows")]
pub fn reveal_in_folder(target: &Path) -> Result<(), String> {
    let arg = if target.is_file() {
        format!("/select,{}", target.display())
    } else {
        target.display().to_string()
    };
    std::process::Command::new("explorer")
        .arg(arg)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
pub fn reveal_in_folder(target: &Path) -> Result<(), String> {
    if target.is_file() {
        std::process::Command::new("open")
            .arg("-R")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    } else {
        std::process::Command::new("open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn reveal_in_folder(target: &Path) -> Result<(), String> {
    let dir = if target.is_file() {
        target.parent().unwrap_or(target)
    } else {
        target
    };
    std::process::Command::new("xdg-open")
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Make a server display name safe to use as a directory component.
///
/// `host:port` is the common case and the colon is illegal in Windows paths,
/// so it is replaced rather than dropped (keeps `a:1` and `a1` distinct).
pub fn sanitize_dir_name(name: &str) -> String {
    const ILLEGAL: &[char] = &['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
    let mut out: String = name
        .chars()
        .map(|c| if ILLEGAL.contains(&c) { '_' } else { c })
        .collect();
    out = out.trim().trim_end_matches('.').to_owned();
    if out.is_empty() {
        out.push_str("server");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_replaces_illegal_chars() {
        assert_eq!(sanitize_dir_name("127.0.0.1:5199"), "127.0.0.1_5199");
        assert_eq!(sanitize_dir_name("a/b"), "a_b");
        assert_eq!(sanitize_dir_name("  x  "), "x");
    }

    #[test]
    fn sanitize_keeps_distinct_names_distinct() {
        assert_ne!(sanitize_dir_name("a:1"), sanitize_dir_name("a1"));
    }

    #[test]
    fn sanitize_handles_empty() {
        assert_eq!(sanitize_dir_name(""), "server");
        assert_eq!(sanitize_dir_name("   "), "server");
    }
}
