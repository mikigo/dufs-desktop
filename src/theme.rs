//! Visual setup: CJK-capable fonts and the Explorer-ish spacing.
//!
//! egui ships no CJK glyphs, so every Chinese file name would render as
//! tofu boxes without this. The fonts are loaded from the Windows font
//! directory at startup rather than bundled, which keeps the binary small and
//! gets the same look as the rest of the OS.

use std::sync::Arc;

use eframe::egui;

/// Fonts to install, in fallback order. `msyh.ttc` is Microsoft YaHei (the
/// Windows UI font for Chinese). None of these contain emoji, so the icon
/// glyphs used by the file table need Segoe UI Emoji appended after them.
const CJK_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\msyhl.ttc",
    r"C:\Windows\Fonts\simhei.ttf",
    r"C:\Windows\Fonts\Deng.ttf",
];

/// Monochrome-friendly emoji font. Segoe UI Emoji renders the folder/file
/// glyphs as coloured bitmaps; Segoe UI Symbol is the fallback for Windows
/// installs where the emoji collection is missing.
const EMOJI_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\seguiemj.ttf",
    r"C:\Windows\Fonts\seguisym.ttf",
];

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let add = |path: &str, prefix: &str, fonts: &mut egui::FontDefinitions| -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            return false;
        };
        let name = format!("{prefix}-{}", fonts.font_data.len());
        fonts
            .font_data
            .insert(name.clone(), Arc::new(egui::FontData::from_owned(bytes)));
        // Appended after the built-in font so Latin text keeps egui's metrics,
        // and other scripts fall through to this font only where the earlier
        // ones have no glyph.
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.clone());
        }
        true
    };

    for path in CJK_FONTS {
        add(path, "cjk", &mut fonts);
    }
    // Emoji last: it wins only for glyphs nothing else has.
    for path in EMOJI_FONTS {
        add(path, "emoji", &mut fonts);
    }

    ctx.set_fonts(fonts);
}

/// Apply spacing closer to a native file manager: denser rows, smaller gaps.
///
/// egui 0.38 keeps one style per theme, so both are adjusted; otherwise
/// switching to light mode would restore the default spacing.
pub fn install_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(6.0, 2.0);
        s.button_padding = egui::vec2(8.0, 3.0);
        s.interact_size.y = 22.0;
        // Striping is configured per table style in egui 0.38.
        style.visuals.table.striped = false;
    });
}

pub fn apply_theme(ctx: &egui::Context, theme: &str) {
    ctx.set_theme(match theme {
        "dark" => egui::ThemePreference::Dark,
        "light" => egui::ThemePreference::Light,
        _ => egui::ThemePreference::System,
    });
}

/// A folder glyph for the tree and table. Plain monochrome symbols, not
/// emoji: the coloured emoji bitmaps render at inconsistent sizes and clash
/// with both themes. These come from Segoe UI Symbol on Windows and are
/// covered by the CJK fonts' fallback chain as well.
pub fn dir_icon() -> &'static str {
    // Deliberately not "▸": that is the tree's expand/collapse chevron, and a
    // collapsed folder would otherwise read as "▸ ▸ name".
    "▣"
}

/// Pick a glyph by extension.
pub fn file_icon(name: &str) -> &'static str {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "tiff" => "▣",
        "mp4" | "mkv" | "avi" | "mov" | "flv" | "webm" | "3gp" => "▶",
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" => "♪",
        "zip" | "7z" | "gz" | "bz2" | "xz" | "tar" | "zst" | "rar" | "lz" => "▤",
        "pdf" => "▧",
        "doc" | "docx" | "odt" | "rtf" => "▥",
        "xls" | "xlsx" | "csv" | "ods" => "▦",
        "ppt" | "pptx" | "odp" => "▨",
        "txt" | "md" | "log" | "ini" | "cfg" | "conf" | "toml" | "yaml" | "yml" => "▢",
        "json" | "xml" | "html" | "htm" | "css" | "js" | "ts" | "tsx" | "jsx" => "◇",
        "rs" | "py" | "go" | "c" | "h" | "cpp" | "hpp" | "java" | "cs" | "rb" | "php"
        | "sh" | "bat" | "ps1" => "▹",
        "exe" | "msi" | "dll" | "so" | "dylib" => "⚙",
        "iso" | "img" | "db" | "sqlite" | "sdb" => "▣",
        _ => "▢",
    }
}

/// Format a byte count for the size column. Directories show a dash instead.
pub fn format_size(bytes: u64) -> String {
    humansize::format_size(bytes, humansize::BINARY).to_string()
}

/// dufs reports mtime as epoch milliseconds; show local time like Explorer.
pub fn format_mtime(millis: i64) -> String {
    use std::time::{Duration, UNIX_EPOCH};
    let Ok(dur) = u64::try_from(millis) else {
        return "—".into();
    };
    let when = UNIX_EPOCH + Duration::from_millis(dur);
    // No timezone crate in the dependency list: a plain UTC timestamp is
    // unambiguous, and adding a date library is not worth it for a column.
    let secs = when
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Howard Hinnant's days-to-civil algorithm. Avoids a date-time dependency.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_match_known_values() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
    }

    #[test]
    fn formats_mtime_from_millis() {
        // 1796971207578 ms == 2026-12-11 06:40:07 UTC
        assert_eq!(format_mtime(1_796_971_207_578), "2026-12-11 06:40");
    }

    #[test]
    fn negative_mtime_is_dash() {
        assert_eq!(format_mtime(-1), "—");
    }

    #[test]
    fn icons_are_picked_by_extension() {
        assert_eq!(file_icon("movie.mkv"), "▶");
        assert_eq!(file_icon("archive.tar.gz"), "▤");
        assert_eq!(file_icon("noext"), "▢");
        assert_eq!(file_icon("UPPER.PDF"), "▧");
        // One glyph, so columns stay aligned.
        assert_eq!(dir_icon().chars().count(), 1);
        assert_eq!(file_icon("x.txt").chars().count(), 1);
    }
}
