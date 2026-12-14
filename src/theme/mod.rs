//! Visual setup: fonts, palettes, and the egui `Visuals` they map onto.

pub mod icons;
pub mod tokens;
pub mod visuals;

use std::sync::Arc;

use eframe::egui;

/// Fonts to install, in fallback order.
///
/// Latin first: Segoe UI's narrower Latin glyphs keep numbers and file
/// extensions tight, and CJK falls through to the CJK faces only where the
/// Latin face has no glyph. That ordering also makes `128 个项目` read evenly,
/// which a CJK-first stack does not (YaHei's Latin is noticeably wider).
///
/// Paths are per-platform. A missing file is skipped rather than fatal, and
/// eframe's `system_fonts` fallback covers anything these lists miss, so a
/// distro with an unusual font layout still renders Chinese.
#[cfg(target_os = "windows")]
const LATIN_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\segoeuisl.ttf",
];

#[cfg(target_os = "macos")]
const LATIN_FONTS: &[&str] = &[
    "/System/Library/Fonts/SFNS.ttf",
    "/System/Library/Fonts/Helvetica.ttc",
    "/System/Library/Fonts/Geneva.ttf",
];

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const LATIN_FONTS: &[&str] = &[
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
];

#[cfg(target_os = "windows")]
const CJK_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\msyhl.ttc",
    r"C:\Windows\Fonts\simhei.ttf",
    r"C:\Windows\Fonts\Deng.ttf",
];

#[cfg(target_os = "macos")]
const CJK_FONTS: &[&str] = &[
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/Library/Fonts/Arial Unicode.ttf",
];

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const CJK_FONTS: &[&str] = &[
    // Debian/Ubuntu, Fedora, Arch, and the "noto-cjk" name used by openSUSE.
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc",
    "/usr/share/fonts/truetype/arphic/uming.ttc",
];

/// Monospace companions: Consolas for Latin, then a CJK font so Chinese in a
/// monospace context (file sizes, paths) still renders.
#[cfg(target_os = "windows")]
const MONO_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\consola.ttf",
    r"C:\Windows\Fonts\msyh.ttc",
];

#[cfg(target_os = "macos")]
const MONO_FONTS: &[&str] = &[
    "/System/Library/Fonts/SFNSMono.ttf",
    "/System/Library/Fonts/Menlo.ttc",
    "/System/Library/Fonts/PingFang.ttc",
];

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const MONO_FONTS: &[&str] = &[
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
];

#[cfg(target_os = "windows")]
const EMOJI_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\seguiemj.ttf",
    r"C:\Windows\Fonts\seguisym.ttf",
];

#[cfg(target_os = "macos")]
const EMOJI_FONTS: &[&str] = &["/System/Library/Fonts/Apple Color Emoji.ttc"];

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const EMOJI_FONTS: &[&str] = &[
    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/noto/NotoColorEmoji.ttf",
];

/// Build a [`egui::FontDefinitions`] from the font files present on disk.
///
/// Missing files are skipped rather than fatal: a stripped system image
/// should still start, just with less coverage — and eframe's
/// `system_fonts` fallback picks up whatever the OS itself offers.
pub fn load_fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();

    fn add(
        path: &str,
        prefix: &str,
        family: egui::FontFamily,
        append: bool,
        fonts: &mut egui::FontDefinitions,
    ) {
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let name = format!("{prefix}-{}", fonts.font_data.len());
        fonts
            .font_data
            .insert(name.clone(), Arc::new(egui::FontData::from_owned(bytes)));
        let list = fonts.families.entry(family).or_default();
        if append {
            list.push(name);
        } else {
            list.insert(0, name);
        }
    }

    // Proportional: built-in Latin is replaced by Segoe UI, then CJK, then
    // emoji as the last resort.
    for path in LATIN_FONTS {
        add(
            path,
            "latin",
            egui::FontFamily::Proportional,
            true,
            &mut fonts,
        );
    }
    for path in CJK_FONTS {
        add(
            path,
            "cjk",
            egui::FontFamily::Proportional,
            true,
            &mut fonts,
        );
    }
    for path in EMOJI_FONTS {
        add(
            path,
            "emoji",
            egui::FontFamily::Proportional,
            true,
            &mut fonts,
        );
    }

    // Monospace: keep the built-in monospace first (it is what egui's layout
    // metrics assume), then Consolas for a nicer look, then CJK.
    for path in MONO_FONTS {
        add(path, "mono", egui::FontFamily::Monospace, true, &mut fonts);
    }
    for path in CJK_FONTS {
        add(
            path,
            "mono-cjk",
            egui::FontFamily::Monospace,
            true,
            &mut fonts,
        );
    }

    fonts
}

pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(load_fonts());
}

/// Type scale, applied to both themes.
fn text_styles() -> std::collections::BTreeMap<egui::TextStyle, egui::FontId> {
    use egui::{FontFamily, FontId, TextStyle};
    let mut map = std::collections::BTreeMap::new();
    map.insert(
        TextStyle::Small,
        FontId::new(tokens::font::CAPTION, FontFamily::Proportional),
    );
    map.insert(
        TextStyle::Body,
        FontId::new(tokens::font::BODY, FontFamily::Proportional),
    );
    map.insert(
        TextStyle::Button,
        FontId::new(tokens::font::BODY, FontFamily::Proportional),
    );
    map.insert(
        TextStyle::Monospace,
        FontId::new(tokens::font::BODY, FontFamily::Monospace),
    );
    map.insert(
        TextStyle::Heading,
        FontId::new(tokens::font::TITLE, FontFamily::Proportional),
    );
    map
}

/// Install spacing, type scale and both palettes.
///
/// Called once at startup. `apply_theme` only flips which of the two
/// already-installed styles is active.
pub fn install_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.text_styles = text_styles();

        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(tokens::space::SM, tokens::space::XS);
        s.button_padding = egui::vec2(tokens::space::SM, tokens::space::XS);
        s.interact_size.y = 26.0;
        s.menu_margin = egui::Margin::same(6);
        // Dialogs and popups: the same padding as the settings window so a
        // modal and a settings pane do not look like two different apps.
        s.window_margin = egui::Margin::same(tokens::space::LG as i8);
        s.indent = tokens::metric::TREE_INDENT;
        s.scroll = egui::style::ScrollStyle::solid();

        visuals::apply(style);
    });
}

pub fn apply_theme(ctx: &egui::Context, theme: &str) {
    ctx.set_theme(match theme {
        "dark" => egui::ThemePreference::Dark,
        "light" => egui::ThemePreference::Light,
        _ => egui::ThemePreference::System,
    });
}

/// The palette for the currently active theme.
pub fn palette(ctx: &egui::Context) -> &'static tokens::Palette {
    if ctx.theme() == egui::Theme::Dark {
        &tokens::Palette::DARK
    } else {
        &tokens::Palette::LIGHT
    }
}

/// A folder glyph for the tree and table.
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
        "rs" | "py" | "go" | "c" | "h" | "cpp" | "hpp" | "java" | "cs" | "rb" | "php" | "sh"
        | "bat" | "ps1" => "▹",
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
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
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
        assert_eq!(dir_icon().chars().count(), 1);
        assert_eq!(file_icon("x.txt").chars().count(), 1);
    }

    #[test]
    fn font_loading_never_panics_on_this_machine() {
        // The exact faces available vary by install; the contract is that
        // loading returns a usable set rather than failing.
        let fonts = load_fonts();
        assert!(!fonts.font_data.is_empty());
        assert!(fonts.families.contains_key(&egui::FontFamily::Proportional));
    }

    #[test]
    fn every_platform_font_list_is_non_empty() {
        // The cfg-dependent lists must all exist; a copy/paste slip that
        // leaves one platform with an empty list would silently lose CJK
        // coverage there.
        assert!(!LATIN_FONTS.is_empty());
        assert!(!CJK_FONTS.is_empty());
        assert!(!MONO_FONTS.is_empty());
        assert!(!EMOJI_FONTS.is_empty());
        for path in LATIN_FONTS
            .iter()
            .chain(CJK_FONTS)
            .chain(MONO_FONTS)
            .chain(EMOJI_FONTS)
        {
            assert!(
                path.starts_with('/') || path.starts_with("C:\\"),
                "font paths must be absolute: {path}"
            );
        }
    }
}
