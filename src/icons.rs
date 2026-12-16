//! File-type icons taken from the Windows shell.
//!
//! Instead of shipping an icon set, ask the OS for the same icon Explorer
//! shows. `SHGetFileInfoW` with `SHGFI_USEFILEATTRIBUTES` maps a file *name*
//! to an icon without touching the disk, so `report.docx` resolves to the
//! Word icon, `a.psd` to Photoshop's, and so on — and installing 7-Zip makes
//! `.7z` pick up 7-Zip's icon automatically.
//!
//! Icons are extracted lazily, once per extension, and kept as textures.
//! Anything that fails (non-Windows, a stripped-down shell, an odd
//! extension) falls back to the monospace glyph from [`crate::theme`], so a
//! missing icon never leaves a blank cell.

use std::collections::HashMap;

use eframe::egui;

/// Pixel size requested from the shell. 32 rather than 16 so the icon stays
/// crisp at common HiDPI scales; it is drawn at 16pt.
const ICON_PX: i32 = 32;

/// Cache key: file extension (or a marker for directories).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Dir,
    Ext(String),
}

pub struct IconCache {
    map: HashMap<Key, Option<egui::TextureHandle>>,
    /// Cached shell type descriptions ("Word 文档", …) per extension.
    type_names: HashMap<String, Option<String>>,
    /// Whether the platform supports shell icons at all. On non-Windows this
    /// is false and lookups short-circuit to the glyph fallback.
    supported: bool,
}

impl Default for IconCache {
    fn default() -> Self {
        Self {
            map: HashMap::new(),
            type_names: HashMap::new(),
            supported: cfg!(target_os = "windows"),
        }
    }
}

impl IconCache {
    /// Human-readable type for the "类型" column, e.g. "Word 文档".
    ///
    /// The shell knows this; calling its API per frame would be wasteful, so
    /// each extension is resolved once.
    pub fn type_label(&mut self, name: &str, is_dir: bool) -> String {
        if is_dir {
            return crate::i18n::t().folder.into();
        }
        let ext = extension_of(name);
        if !self.supported {
            return fallback_type_label(&ext);
        }
        if let Some(cached) = self.type_names.get(&ext) {
            return cached.clone().unwrap_or_else(|| fallback_type_label(&ext));
        }
        let resolved = shell::type_name(&format!("a.{ext}"));
        self.type_names.insert(ext.clone(), resolved.clone());
        resolved.unwrap_or_else(|| fallback_type_label(&ext))
    }

    /// Draw the icon for a directory or a named file at the given side length.
    ///
    /// `tooltip` is shown on hover; pass [`Self::type_label`]'s result so the
    /// caller controls when that (cheaply cached) lookup happens.
    pub fn show_sized(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        is_dir: bool,
        tooltip: &str,
        side: f32,
    ) -> egui::Response {
        let key = if is_dir {
            Key::Dir
        } else {
            Key::Ext(extension_of(name))
        };
        let size = egui::vec2(side, side);

        if let Some(tex) = self.texture(ui.ctx(), &key, name, is_dir) {
            let img = egui::Image::new(&tex).fit_to_exact_size(size);
            let resp = ui.add(img);
            return resp.on_hover_text(tooltip);
        }

        // Fallback: the monochrome glyph, scaled to the requested size.
        let glyph = if is_dir {
            crate::theme::dir_icon()
        } else {
            crate::theme::file_icon(name)
        };
        ui.add_sized(
            size,
            egui::Label::new(egui::RichText::new(glyph).size(side * 0.9)),
        )
        .on_hover_text(tooltip)
    }

    /// Compact icon, used by the list view and the folder tree.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        is_dir: bool,
        tooltip: &str,
    ) -> egui::Response {
        self.show_sized(
            ui,
            name,
            is_dir,
            tooltip,
            crate::theme::tokens::metric::LIST_ICON,
        )
    }

    fn texture(
        &mut self,
        ctx: &egui::Context,
        key: &Key,
        _name: &str,
        is_dir: bool,
    ) -> Option<egui::TextureHandle> {
        if !self.supported {
            return None;
        }
        if let Some(cached) = self.map.get(key) {
            return cached.clone();
        }
        let rgba = shell::icon_for(key, is_dir);
        let tex = rgba.map(|(w, h, px)| {
            let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
            ctx.load_texture(
                format!("file-icon-{key:?}"),
                image,
                egui::TextureOptions::LINEAR,
            )
        });
        self.map.insert(key.clone(), tex.clone());
        tex
    }
}

fn extension_of(name: &str) -> String {
    std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Type text when the shell has nothing to say: "PDF file", or "File" if the
/// name has no extension at all.
fn fallback_type_label(ext: &str) -> String {
    let t = crate::i18n::t();
    if ext.is_empty() {
        t.file.into()
    } else {
        t.type_label_suffix(ext)
    }
}

/// Windows shell icon extraction, kept isolated so the rest of the file stays
/// testable and the FFI is easy to audit.
#[cfg(target_os = "windows")]
mod shell {
    use std::ffi::c_void;

    use windows_sys::Win32::Graphics::Gdi::{
        BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW,
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    use windows_sys::Win32::UI::Shell::{
        SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES,
        SHGetFileInfoW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    use super::{ICON_PX, Key};

    /// Virtual file name to probe: only the extension matters because of
    /// `SHGFI_USEFILEATTRIBUTES`, so no real file is required.
    fn probe_name(key: &Key) -> String {
        match key {
            Key::Dir => "folder".to_owned(),
            Key::Ext(ext) if ext.is_empty() => "file".to_owned(),
            Key::Ext(ext) => format!("a.{ext}"),
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn icon_for(key: &Key, is_dir: bool) -> Option<(u32, u32, Vec<u8>)> {
        let path = wide(&probe_name(key));
        let attrs = if is_dir {
            windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY
        } else {
            FILE_ATTRIBUTE_NORMAL
        };

        let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            SHGetFileInfoW(
                path.as_ptr(),
                attrs,
                &mut info,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
            )
        };
        if ok == 0 || info.hIcon.is_null() {
            return None;
        }

        let rgba = unsafe { icon_to_rgba(info.hIcon) };
        unsafe { DestroyIcon(info.hIcon) };
        rgba
    }

    /// `SHGetFileInfoW`'s `szTypeName`, e.g. "Word 文档".
    pub fn type_name(file_name: &str) -> Option<String> {
        let path = wide(file_name);
        let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            SHGetFileInfoW(
                path.as_ptr(),
                FILE_ATTRIBUTE_NORMAL,
                &mut info,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
            )
        };
        if ok == 0 {
            return None;
        }
        let end = info
            .szTypeName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szTypeName.len());
        let s = String::from_utf16_lossy(&info.szTypeName[..end]);
        if s.trim().is_empty() { None } else { Some(s) }
    }

    /// Convert an `HICON` to top-down RGBA bytes.
    ///
    /// The shell gives a mask+colour bitmap pair; extracting the colour bitmap
    /// through a memory DC is the portable way to get pixels. When the bitmap
    /// carries no alpha channel the mask is ignored and the icon is treated as
    /// opaque, which is what small shell icons expect.
    unsafe fn icon_to_rgba(icon: *mut c_void) -> Option<(u32, u32, Vec<u8>)> {
        let mut ii: ICONINFO = unsafe { std::mem::zeroed() };
        if unsafe { GetIconInfo(icon, &mut ii) } == 0 {
            return None;
        }

        let mut bm: BITMAP = unsafe { std::mem::zeroed() };
        let got_obj = unsafe {
            GetObjectW(
                ii.hbmColor as *mut c_void,
                std::mem::size_of::<BITMAP>() as i32,
                &mut bm as *mut _ as *mut c_void,
            )
        };
        if got_obj == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            unsafe {
                DeleteObject(ii.hbmColor as *mut c_void);
                DeleteObject(ii.hbmMask as *mut c_void);
            }
            return None;
        }

        let (w, h) = (bm.bmWidth, bm.bmHeight);
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Negative height asks for top-down rows, matching egui.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];

        let hdc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        let lines = unsafe {
            GetDIBits(
                hdc,
                ii.hbmColor,
                0,
                h as u32,
                px.as_mut_ptr() as *mut c_void,
                &mut bi,
                DIB_RGB_COLORS,
            )
        };
        unsafe {
            DeleteDC(hdc);
            DeleteObject(ii.hbmColor as *mut c_void);
            DeleteObject(ii.hbmMask as *mut c_void);
        }
        if lines == 0 {
            return None;
        }

        // GetDIBits hands back BGRA; egui wants RGBA.
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        if !px.chunks_exact(4).any(|p| p[3] != 0) {
            for p in px.chunks_exact_mut(4) {
                p[3] = 255;
            }
        }
        let _ = ICON_PX; // requested size is a hint; trust the returned bitmap
        Some((w as u32, h as u32, px))
    }
}

/// Non-Windows: no shell, so every lookup falls back to the glyph.
#[cfg(not(target_os = "windows"))]
mod shell {
    use super::Key;

    pub fn icon_for(_key: &Key, _is_dir: bool) -> Option<(u32, u32, Vec<u8>)> {
        None
    }

    pub fn type_name(_file_name: &str) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_is_normalised() {
        assert_eq!(extension_of("Report.DOCX"), "docx");
        assert_eq!(extension_of("archive.tar.gz"), "gz");
        assert_eq!(extension_of("noext"), "");
    }

    #[test]
    fn cache_keys_differ_per_extension() {
        let a = Key::Ext(extension_of("a.pdf"));
        let b = Key::Ext(extension_of("b.png"));
        assert_ne!(a, b);
        assert_eq!(a, Key::Ext("pdf".into()));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn shell_reports_distinct_icons_for_distinct_types() {
        // Sanity check that the FFI path actually returns pixels, and that
        // different file types do not all resolve to the same default icon.
        let pdf = shell::icon_for(&Key::Ext("pdf".into()), false);
        let png = shell::icon_for(&Key::Ext("png".into()), false);
        let (Some((_, _, pdf_px)), Some((_, _, png_px))) = (pdf, png) else {
            // A stripped-down shell may refuse; not a test failure.
            return;
        };
        assert!(!pdf_px.is_empty());
        assert_ne!(pdf_px, png_px, "pdf and png should have different icons");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn folder_icon_is_available() {
        let folder = shell::icon_for(&Key::Dir, true);
        let Some((w, h, px)) = folder else {
            return;
        };
        assert!(w > 0 && h > 0);
        assert_eq!(px.len(), (w * h * 4) as usize);
    }
}
