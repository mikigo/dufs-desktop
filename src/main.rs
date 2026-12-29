//! dufs-desktop: a desktop file manager for dufs servers.

// Build a GUI-subsystem binary on Windows. Without this, rustc links a
// console-subsystem PE, so double-clicking the exe flashes a cmd window
// before the app window appears. `not(test)` keeps the test harness on the
// console subsystem so `cargo test` output stays visible.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod api;
mod app;
mod config;
mod i18n;
mod icons;
mod remote_path;
mod secrets;
mod shell;
mod state;
mod theme;
mod worker;

impl eframe::App for app::App {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        app::show(self, ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Persist whatever the user changed even if they never hit "保存".
        if self.config_dirty {
            self.config.ui = config::UiConfig {
                theme: self.ui.theme.clone(),
                view: self.ui.view_mode.as_config().into(),
                sidebar_width: self.ui.sidebar_width,
                language: self.ui.language.as_config().into(),
            };
            let _ = self.config.save();
        }
        // Stop the worker thread explicitly instead of relying on process exit.
        self.worker.send(worker::Cmd::Shutdown);
    }
}

fn main() -> eframe::Result<()> {
    // Pick an initial size that fits the current monitor's work area. The size
    // is in logical points and gets multiplied by the DPI scale, so a fixed
    // 1120x720 would be 1680x1080 physical pixels at 150%.
    let (logical_w, logical_h) = initial_window_size();

    // eframe restores the last window geometry from its persistence file and
    // ignores `with_inner_size` whenever such a record exists. If that saved
    // size is clearly smaller than what we would open now (left over from an
    // earlier build with a tiny default), drop the window entry so the new
    // default applies. Larger saved sizes are the user's own choice and stay.
    if let Some((saved_w, saved_h)) = saved_window_size()
        && (saved_w < logical_w * 0.9 || saved_h < logical_h * 0.9)
    {
        forget_saved_window_size();
    }

    // Windows machines without a working GPU driver expose the GDI software
    // renderer as "OpenGL 1.1.0", which egui_glow refuses with
    // `PainterError(egui_glow requires opengl 2.0+)`. The renderer order puts
    // wgpu first in that case, and every attempt after the first one is a
    // retry with the other backend so a wrong guess still ends in a window
    // instead of a silent exit (this is a GUI-subsystem binary: nothing is
    // printed anywhere).
    let mut failures: Vec<(eframe::Renderer, eframe::Error)> = Vec::new();
    for renderer in renderer_order() {
        match run_app(renderer, logical_w, logical_h) {
            Ok(()) => return Ok(()),
            Err(err) => failures.push((renderer, err)),
        }
    }

    let detail = failures
        .iter()
        .map(|(renderer, err)| format!("{}: {err}", renderer_name(*renderer)))
        .collect::<Vec<_>>()
        .join("\n");
    show_startup_error(&detail);

    // Hand the last error back so `cargo run` on a console still shows
    // something useful; the dialog above already covered the GUI case.
    Err(failures
        .pop()
        .map(|(_, err)| err)
        .expect("renderer_order always yields at least one backend"))
}

/// Run the app once with the given renderer.
fn run_app(renderer: eframe::Renderer, logical_w: f32, logical_h: f32) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([logical_w, logical_h])
            .with_min_inner_size([880.0, 560.0])
            .with_app_id("dufs-desktop")
            .with_icon(window_icon()),
        ..Default::default()
    };

    eframe::run_native(
        "dufs-desktop",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}

/// Renderers to try, best first.
///
/// `DUFS_DESKTOP_RENDERER=glow|wgpu` overrides the guess, which is the quickest
/// way to check whether a driver problem is what keeps the app from starting.
fn renderer_order() -> Vec<eframe::Renderer> {
    use eframe::Renderer;

    let forced = std::env::var("DUFS_DESKTOP_RENDERER")
        .ok()
        .map(|value| value.trim().to_ascii_lowercase());

    let preferred = match forced.as_deref() {
        Some("glow") => Renderer::Glow,
        Some("wgpu") => Renderer::Wgpu,
        _ if opengl_is_usable() => Renderer::Glow,
        _ => Renderer::Wgpu,
    };

    let fallback = match preferred {
        Renderer::Glow => Renderer::Wgpu,
        Renderer::Wgpu => Renderer::Glow,
    };

    vec![preferred, fallback]
}

fn renderer_name(renderer: eframe::Renderer) -> &'static str {
    match renderer {
        eframe::Renderer::Glow => "glow (OpenGL)",
        eframe::Renderer::Wgpu => "wgpu (D3D12/Vulkan/Metal)",
    }
}

/// Whether the system OpenGL implementation is at least 2.0.
///
/// Only Windows needs the check: the 1.1 implementation there is a GDI
/// fallback that is present even when no driver is installed, whereas macOS and
/// Linux always expose at least 2.1 (or fail to create a context at all, which
/// the glow attempt below then reports). Any uncertain answer counts as usable
/// so the cheaper renderer is tried first; the retry covers a wrong guess.
#[cfg(windows)]
fn opengl_is_usable() -> bool {
    probe_opengl_version().is_none_or(|(major, _minor)| major >= 2)
}

#[cfg(not(windows))]
fn opengl_is_usable() -> bool {
    true
}

/// Version reported by the current OpenGL implementation, as `(major, minor)`.
///
/// Creates a 1x1 hidden window, hangs a WGL context on it, reads `GL_VERSION`
/// and tears everything down again. `None` means no context could be created at
/// all (no `opengl32.dll` driver path, no pixel format, ...), which is a
/// different failure from "too old" but just as fatal for `egui_glow`.
#[cfg(windows)]
fn probe_opengl_version() -> Option<(u32, u32)> {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
    use windows_sys::Win32::Graphics::OpenGL::{
        ChoosePixelFormat, GL_VERSION, PFD_DRAW_TO_WINDOW, PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA,
        PIXELFORMATDESCRIPTOR, SetPixelFormat, glGetString, wglCreateContext, wglDeleteContext,
        wglMakeCurrent,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // A system-provided window class avoids registering our own: the probe only
    // needs a real HWND to hang a device context and a GL context on.
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();

    // SAFETY: every handle used below is created in this block and released
    // before returning; out-parameters point at initialized locals of the right
    // type; `glGetString` is checked for null and its result is a
    // NUL-terminated string owned by the GL implementation.
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return None;
        }

        let hdc = GetDC(hwnd);
        if hdc.is_null() {
            DestroyWindow(hwnd);
            return None;
        }

        let mut format_desc: PIXELFORMATDESCRIPTOR = std::mem::zeroed();
        format_desc.nSize = std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16;
        format_desc.nVersion = 1;
        format_desc.dwFlags = PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL;
        format_desc.iPixelType = PFD_TYPE_RGBA;
        format_desc.cColorBits = 32;

        let format = ChoosePixelFormat(hdc, &format_desc);
        if format == 0 || SetPixelFormat(hdc, format, &format_desc) == 0 {
            ReleaseDC(hwnd, hdc);
            DestroyWindow(hwnd);
            return None;
        }

        let context = wglCreateContext(hdc);
        if context.is_null() || wglMakeCurrent(hdc, context) == 0 {
            if !context.is_null() {
                wglDeleteContext(context);
            }
            ReleaseDC(hwnd, hdc);
            DestroyWindow(hwnd);
            return None;
        }

        let raw = glGetString(GL_VERSION);
        let version = if raw.is_null() {
            None
        } else {
            let text = std::ffi::CStr::from_ptr(raw.cast()).to_string_lossy();
            parse_gl_version(&text)
        };

        wglMakeCurrent(hdc, std::ptr::null_mut());
        wglDeleteContext(context);
        ReleaseDC(hwnd, hdc);
        DestroyWindow(hwnd);

        version
    }
}

/// Parse `"4.6.0 NVIDIA 566.03"` / `"1.1.0"` into `(4, 6)` / `(1, 1)`.
#[cfg(windows)]
fn parse_gl_version(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().split(['.', ' ', '-']);
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Show a fatal startup error.
///
/// `main` returns before eframe has any window, and the release binary is
/// built with `windows_subsystem = "windows"`, so stderr goes nowhere visible.
fn show_startup_error(detail: &str) {
    let message = format!(
        "dufs-desktop 无法启动：无法初始化图形界面。\n\
         dufs-desktop could not start: graphics initialization failed.\n\n\
         本机的 OpenGL 与 Direct3D 12 / Vulkan 都不可用。常见原因：未安装显卡驱动、\
         在远程桌面或虚拟机中运行且未启用 GPU 加速。\n\
         Neither OpenGL 2.0+ nor Direct3D 12 / Vulkan is available. Usually a \
         missing GPU driver, or a remote desktop / VM session without GPU \
         acceleration.\n\n\
         详细信息 / Details:\n{detail}"
    );

    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

        let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
        let caption: Vec<u16> = "dufs-desktop".encode_utf16().chain([0]).collect();
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }

    #[cfg(not(windows))]
    eprintln!("{message}");
}

/// The window icon, decoded from `assets/icon.png` at build time.
///
/// eframe does not pick up the icon embedded in the PE resources — that one
/// only shows in Explorer — so the same artwork is passed here for the title
/// bar and taskbar. On macOS and Linux there is no PE resource at all, so this
/// is the only icon the window gets.
fn window_icon() -> eframe::egui::IconData {
    // Decoding the committed PNG keeps the icon pipeline free of external
    // tools (the script that used to dump raw RGBA is not part of the repo).
    match eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        Ok(icon) => icon,
        // A missing or corrupt icon must not stop the app from starting.
        Err(_) => eframe::egui::IconData {
            rgba: vec![0; 32 * 32 * 4],
            width: 32,
            height: 32,
        },
    }
}

/// Last window size eframe persisted, in logical points.
///
/// eframe stores a small RON document in `<data dir>/app.ron`. Parsing it by
/// hand avoids pulling in a RON dependency just to read two numbers; the
/// pattern is stable across the 0.38 series and a miss simply falls back to
/// the computed default.
fn saved_window_size() -> Option<(f32, f32)> {
    // Same location eframe's FileStorage uses:
    // ProjectDirs::from("", "", app_id).data_dir() / "app.ron"
    let data_dir = directories::ProjectDirs::from("", "", "dufs-desktop")?
        .data_dir()
        .to_path_buf();
    let text = std::fs::read_to_string(data_dir.join("app.ron")).ok()?;
    let idx = text.find("inner_size_points:(")?;
    let rest = &text[idx + "inner_size_points:(".len()..];
    let end = rest.find(')')?;
    let body = &rest[..end];
    let mut parts = body.split(',');
    let x = parts.next()?.trim().strip_prefix("x:")?.trim();
    let y = parts.next()?.trim().strip_prefix("y:")?.trim();
    Some((x.parse().ok()?, y.parse().ok()?))
}

/// Remove eframe's saved window geometry, keeping the rest of its state.
///
/// The file is a flat JSON object with one entry per line (`"key": value,`),
/// so dropping the `window` line is enough and avoids a full round-trip.
fn forget_saved_window_size() {
    let Some(data_dir) =
        directories::ProjectDirs::from("", "", "dufs-desktop").map(|d| d.data_dir().to_path_buf())
    else {
        return;
    };
    let path = data_dir.join("app.ron");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let filtered: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("\"window\":"))
        .collect();
    // Trailing commas are legal here (ron accepts them), so no fix-up needed.
    let _ = std::fs::write(&path, filtered.join("\n"));
}

/// Size in logical points that leaves a margin on the primary monitor.
fn initial_window_size() -> (f32, f32) {
    // Fallback for non-Windows or if the work-area query fails. eframe does
    // not expose monitor info before `run_native`; on macOS and Linux the
    // compositor clamps the window to the screen anyway, so this is only a
    // hint.
    let (want_w, want_h) = (1280.0_f32, 820.0_f32);

    // Ask Win32 for the work area (the screen minus taskbar and other
    // appbars) so the default window leaves a visible margin on large
    // displays instead of using the fixed hint above.
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};

        let mut area = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `area` is a valid, correctly sized out-parameter.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                &mut area as *mut _ as *mut core::ffi::c_void,
                0,
            )
        };
        if ok == 0 {
            return (want_w, want_h);
        }
        let dpi = unsafe { GetDpiForSystem() } as f32;
        let scale = dpi / 96.0;
        let avail_w = (area.right - area.left) as f32 / scale;
        let avail_h = (area.bottom - area.top) as f32 / scale;

        // A comfortable default: large enough to show the tree, four columns
        // and a good number of rows, but with visible desktop margin so the
        // window reads as a window rather than a near-maximised one.
        let w = (avail_w * 0.66).clamp(1080.0, 1440.0).min(avail_w - 40.0);
        let h = (avail_h * 0.72).clamp(680.0, 940.0).min(avail_h - 40.0);
        return (w.round(), h.round());
    }

    #[allow(unreachable_code)]
    (want_w, want_h)
}
