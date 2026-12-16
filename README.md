<p align="center">
  <img src="assets/icon.png" width="112" alt="dufs-desktop">
</p>

<h1 align="center">dufs-desktop</h1>

<p align="center">
  <strong>Use files on a dufs server as if they were local.</strong><br>
  <sub>A desktop client built with Rust and <a href="https://github.com/emilk/egui">egui</a>,
  made for <a href="https://github.com/sigoden/dufs">dufs</a> file servers.</sub>
</p>

<p align="center">
  <a href="README_zh.md">中文</a>
</p>

![File list in the light theme](assets/light.png)

> **Compatibility:** tested against **dufs 0.47**, covering JSON listings, `PUT`,
> `MKCOL`, `MOVE`, `COPY`, the `?json` directory probe, `?zip` folder archives and
> Basic auth. Other 0.4x releases are expected to work; older versions are untested.

## Features

- **Multiple servers**: switch instantly; each server keeps its own current folder, history and expanded tree state.
- **UI language**: English and Chinese, chosen in Settings; English by default.
- **Browsing**: lazily loaded folder tree; breadcrumbs that can be clicked or typed into; list and icon views; sortable column headers with folders always first.
- **Selection**: drag to rubber-band select (auto-scrolls at the edges and keeps rows selected once they scroll out of view); `Ctrl`/`Shift` + drag extends; clicking empty space clears; right-clicking an item keeps the whole selection, so delete, move and download act on all of it.
- **File operations**: double-click to open; save as, delete (with confirmation), new folder; move and rename in one dialog (a name renames, a path moves); upload and drag-and-drop (folders keep their structure, with optional server-side backup of overwritten files in configured folders; files under the `/backup` tree cannot be moved or deleted); recursive search; folder downloads are zipped by the server.
- **System integration**: files open in their default application; passwords live in the OS credential store; file icons come from the shell on Windows; the staging folder can clean up old files automatically.
- **Networking**: HTTP Basic auth; per-server TLS verification and proxy settings; `--path-prefix` deployments are supported.

### Keyboard shortcuts

| Key | Action |
|---|---|
| `F5` | Refresh |
| `F2` | Move / rename (a name renames, a path moves) |
| `Delete` | Delete the selected items |
| `Ctrl` + `A` | Select all |
| `Backspace` | Go to the parent folder |
| `Ctrl` + click | Toggle selection |
| `Shift` + click | Select a range |
| Drag | Rubber-band select; `Ctrl`/`Shift` + drag extends |
| `Esc` | Close the dialog; cancel a selection drag |

![Icon view](assets/icons.png)

## Install

Download the package for your platform from the
[Releases](https://github.com/mikigo/dufs-desktop/releases) page: pick the latest
release and choose the file under **Assets** that matches your OS and architecture.

| Platform | Architecture | File to download |
|---|---|---|
| Windows | x86_64 (most Intel/AMD machines) | `dufs-desktop-<ver>-windows-x86_64.zip` |
| Windows | arm64 | `dufs-desktop-<ver>-windows-aarch64.zip` |
| Linux | x86_64 | `dufs-desktop_<ver>_amd64.deb` or `dufs-desktop-<ver>-linux-x86_64.tar.gz` |
| Linux | arm64 | `dufs-desktop_<ver>_arm64.deb` or `dufs-desktop-<ver>-linux-aarch64.tar.gz` |
| macOS | Apple silicon (M1 and later) | `dufs-desktop-<ver>-macos-aarch64.dmg` |
| macOS | Intel | `dufs-desktop-<ver>-macos-x86_64.dmg` |

macOS releases also include a `.tar.gz` holding the same `.app`, if you would
rather not use the dmg.

> Not sure which architecture you have? On Windows, check **Settings → System →
> About → System type**. On macOS, look at **About This Mac**. On Linux, run
> `uname -m` (`x86_64` or `aarch64`).

Installation per platform:

- **Windows**: unzip and run. Only system DLLs are required at runtime. If
  SmartScreen blocks the first launch, choose **More info → Run anyway**.
- **Linux**: `sudo dpkg -i dufs-desktop_<ver>_amd64.deb` installs it with a menu
  entry and icon, or unpack the tar.gz and run the `dufs-desktop` binary inside.
  Requires GL (Mesa), X11 or Wayland, `xdg-desktop-portal` (file dialogs),
  Secret Service (password storage) and a CJK font (Noto Sans CJK or WenQuanYi)
  for Chinese text.
- **macOS**: open the dmg and drag the app into Applications. The bundle is
  neither signed nor notarised; on first launch, right-click and choose **Open**,
  or run `xattr -dr com.apple.quarantine /Applications/dufs-desktop.app`.

## Build from source

```sh
cargo build --release
```

On the Windows `x86_64-pc-windows-gnu` target there is one prerequisite: the
`windows-sys` crates declare their system DLLs with
`#[link(kind = "raw-dylib")]`, so rustc generates import libraries by invoking
`dlltool`, which in turn needs the assembler `as`. The GNU toolchains shipped by
envxx and rustup include `dlltool` but not `as`, so these must be on `PATH`:
`as.exe`, `dlltool.exe`, `ld.exe` (plus their runtime dependencies `libz-1.dll`,
`zlib1.dll`, `libzlibwapi.dll`, `libintl-8.dll`, `libzstd.dll` and
`libiconv-2.dll`). Without those, the tools fail with `0xc000007b`,
"CreateProcess", or a missing `*_imports.lib` instead of the real cause. Git for
Windows ships the last three under `C:\Program Files\Git\ucrt64\bin`.

Put them somewhere stable, for example
`%USERPROFILE%\.envxx\runtime\rust\<ver>\tools\binutils`, and add that folder to
`PATH`. The repository's `build.bat` adds it (and Git's `ucrt64\bin` for the
DLLs) for the duration of the build, so `build.bat --release` works from both
cmd and PowerShell. Alternatively copy `as.exe`, `dlltool.exe` and the DLLs
above into the Rust toolchain's own `bin` directory, which is already on
`PATH`: plain `cargo build` then needs no extra setup. That copy does not
survive a toolchain upgrade.

## Configuration

The config file lives in the platform's config directory:

| Platform | Path |
|---|---|
| Windows | `%APPDATA%\dufs-desktop\config.json` |
| macOS | `~/Library/Application Support/dufs-desktop/config.json` |
| Linux | `~/.config/dufs-desktop/config.json` |

Servers can also be added and removed from the **Settings** window.

```jsonc
{
  "servers": [
    {
      "name": "Home NAS",            // blank shows host:port instead
      "base_url": "http://192.168.1.20:5000",
      "path_prefix": "",            // dufs --path-prefix, without slashes
      "username": "admin",
      "save_password": true,        // password goes to the OS credential store
      "skip_tls_verify": false,     // set true for self-signed certificates
      "use_proxy": false,           // keep false for LAN servers
      "download_dir": "D:/Downloads/dufs",
      "upload_backup_dirs": ["/photos", "/folder1"]  // back up overwritten uploads here
    }
  ],
  "ui": {
    "theme": "system",              // system | dark | light
    "language": "en",               // en | zh, defaults to en
    "view": "list",                 // list | icons
    "sidebar_width": 240            // folder-tree width in points, 160-480
  },
  "temp_dir": "",                   // staging folder for opened files; blank is ~/.dufs-desktop
  "temp_cleanup": {
    "enabled": false,               // delete old staging files automatically (off by default)
    "days": 7                       // how many days old a file must be
  }
}
```

Automatic cleanup only touches staged files under `temp_dir`; the download
folder is never affected. It runs once at startup, then at most once an hour as
files are opened. A `days` value below 1 deletes nothing.
