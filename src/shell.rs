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
        return Err(crate::i18n::t()
            .shell_open_failed
            .replace("{rc}", &rc.to_string()));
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

/// What one cleanup pass did, for the status message.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CleanupReport {
    /// Files deleted.
    pub deleted: usize,
    /// Files that could not be deleted (locked, permission denied, …).
    pub failed: usize,
    /// Bytes reclaimed, for a friendlier message.
    pub freed: u64,
}

impl CleanupReport {
    pub fn is_empty(&self) -> bool {
        self.deleted == 0 && self.failed == 0
    }
}

/// Delete files under `root` whose modification time is older than `days`.
///
/// Only this staging tree is touched: the caller passes the directory the app
/// created for double-clicked files, never a download or user directory.
/// Directories themselves are never removed — the tree structure is cheap to
/// keep and removing it would be a surprising side effect.
///
/// Symlinks are skipped rather than followed: following one would delete a
/// file outside the staging root, and a link loop would spin forever.
/// Errors on individual files are counted, not propagated: one locked file
/// must not stop the rest of the sweep.
pub fn cleanup_older_than(root: &Path, days: u32, now: std::time::SystemTime) -> CleanupReport {
    let mut report = CleanupReport::default();
    // A zero or absurd age means "don't delete anything"; the guard lives
    // here so a bad config value cannot wipe the staging area.
    if days == 0 {
        return report;
    }
    let cutoff = match now.checked_sub(std::time::Duration::from_secs(
        u64::from(days).saturating_mul(24 * 60 * 60),
    )) {
        Some(cutoff) => cutoff,
        None => return report,
    };
    visit(root, cutoff, &mut report);
    report
}

fn visit(dir: &Path, cutoff: std::time::SystemTime, report: &mut CleanupReport) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            visit(&path, cutoff, report);
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        // A file with no readable mtime has no safe age to judge; leave it.
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if modified >= cutoff {
            continue;
        }
        let size = meta.len();
        match std::fs::remove_file(&path) {
            Ok(()) => {
                report.deleted += 1;
                report.freed = report.freed.saturating_add(size);
            }
            Err(_) => report.failed += 1,
        }
    }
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

    /// A scratch directory under the system temp dir, removed on drop.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "dufs-cleanup-{tag}-{}-{:?}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            std::fs::create_dir_all(&dir).expect("create scratch dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Set a file's mtime far enough in the past to be eligible for cleanup.
    ///
    /// Returns whether it worked. Some CI filesystems (overlayfs in a
    /// container, for one) refuse `utimensat`, and a test that panicked on
    /// that would fail for reasons unrelated to the code under test.
    #[cfg(unix)]
    fn age(path: &Path, days_ago: u64) -> bool {
        let when = std::time::SystemTime::now()
            - std::time::Duration::from_secs(days_ago * 24 * 60 * 60 + 60);
        set_mtime(path, when)
    }

    #[cfg(unix)]
    fn set_mtime(path: &Path, when: std::time::SystemTime) -> bool {
        // `filetime` is not a dependency; the std way to backdate a file on
        // unix is by opening it and calling `set_times` on the handle.
        let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) else {
            return false;
        };
        file.set_times(std::fs::FileTimes::new().set_modified(when))
            .is_ok()
    }

    #[test]
    fn cleanup_with_zero_days_deletes_nothing() {
        let dir = Scratch::new("zero-days");
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let report = cleanup_older_than(dir.path(), 0, std::time::SystemTime::now());
        assert!(report.is_empty());
        assert!(dir.path().join("a.txt").exists());
    }

    #[test]
    fn cleanup_keeps_recent_files() {
        let dir = Scratch::new("recent");
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let report = cleanup_older_than(dir.path(), 7, std::time::SystemTime::now());
        assert_eq!(report.deleted, 0);
        assert!(dir.path().join("a.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_removes_old_files_and_keeps_the_tree() {
        let dir = Scratch::new("old");
        let sub = dir.path().join("server");
        std::fs::create_dir_all(&sub).unwrap();
        let old = sub.join("old.bin");
        let new = sub.join("new.bin");
        std::fs::write(&old, b"12345").unwrap();
        std::fs::write(&new, b"67890").unwrap();
        if !age(&old, 10) || !age(&new, 1) {
            // The filesystem rejected the timestamp change; nothing to test.
            return;
        }

        let report = cleanup_older_than(dir.path(), 7, std::time::SystemTime::now());
        assert_eq!(report.deleted, 1, "{report:?}");
        assert_eq!(report.freed, 5);
        assert!(!old.exists(), "the old file must be gone");
        assert!(new.exists(), "the recent file must stay");
        // Directories are kept, only files are removed.
        assert!(sub.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_skips_symlinks() {
        let dir = Scratch::new("links");
        let target = Scratch::new("link-target");
        let outside = target.path().join("keep.txt");
        std::fs::write(&outside, b"x").unwrap();
        let _ = age(&outside, 10);
        let link = dir.path().join("link");
        // Some CI sandboxes refuse symlink creation (EPERM); the property
        // under test cannot be established there, so skip rather than fail.
        if std::os::unix::fs::symlink(&outside, &link).is_err() {
            return;
        }

        let report = cleanup_older_than(dir.path(), 7, std::time::SystemTime::now());
        assert_eq!(report.deleted, 0, "{report:?}");
        assert!(
            outside.exists(),
            "a symlink must not cause an outside delete"
        );
    }
}
