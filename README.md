# dufs-desktop

A desktop file manager for [dufs](https://github.com/sigoden/dufs) servers,
written in Rust with egui. Explorer-style layout: server picker in the top
left, folder tree on the left, file table on the right.

## What works today

- Multiple servers, each with its own connection, history and expanded tree
- Directory tree with lazy loading, breadcrumb / address bar, back / forward / up
- File table: name, modified time, type, size; sort by clicking the headers
- Double-click a folder to enter it; double-click a file to download it
- New folder, upload, download (folders download as a zip via dufs's `?zip`),
  rename, delete with confirmation
- Recursive search (when the server enables `--allow-search`)
- HTTP basic auth; passwords go to Windows Credential Manager, never the config
- Per-server TLS-skip and proxy toggles (LAN servers default to no proxy)
- Chinese UI with system-font CJK rendering

## Running

Requires the project's Rust toolchain (see `envxx.toml`):

```bat
envxx sync
build.bat run
```

Or with a normal rustup toolchain, `cargo run`.

The build uses a short `target-dir` (`.cargo/config.toml`). This is deliberate:
rustc passes `dlltool` a `--temp-prefix` derived from the output path, and on
the GNU Windows toolchain a long path overflows Windows' file-name limits and
every crate using `windows-sys` fails to build. Keep the target dir short.

## Configuration

`%APPDATA%\dufs-desktop\config.json`:

```jsonc
{
  "servers": [
    {
      "name": "家里的 NAS",
      "base_url": "http://192.168.1.20:5000",
      "path_prefix": "",          // dufs --path-prefix, no leading/trailing slash
      "username": "admin",
      "save_password": true,      // password is in Credential Manager, not here
      "skip_tls_verify": false,
      "use_proxy": false,         // off by default: LAN + system proxy = broken
      "download_dir": "D:/Downloads/dufs"
    }
  ],
  "ui": { "theme": "dark" }       // dark | light | system
}
```

Servers can also be added and edited from the UI; the file is a convenience.

## Testing against a local server

```bat
dufs-service.bat
```

Then point a server at `http://127.0.0.1:5000`. The bundled `dufs.exe` and
`sample-files/` are ignored by git.

## Notes on the dufs API

Behaviour that shaped the client, all verified against dufs 0.47:

- `GET /path/?json` returns permissions (`allow_upload`, `allow_delete`, …) for
  that exact directory, so the UI never needs a separate permission probe.
- A missing directory is still `200` with `dir_exists: false`.
- `?q=term` searches recursively and returns paths relative to the request root.
- `MKCOL` and `PUT` create missing parents; `MOVE`/`COPY` need an absolute
  `Destination` URL, and `MOVE` overwrites silently (the client checks first).
- `--path-prefix` must be written without slashes (`files`, not `/files`).

## Layout

| file | role |
|---|---|
| `src/api.rs` | dufs HTTP client, typed errors, streaming transfers |
| `src/worker.rs` | background thread + tokio; UI never blocks on network |
| `src/state.rs` | per-server state, tree/table model, sorting, selection |
| `src/app.rs` | egui UI: chrome, tree, table, dialogs, transfer queue |
| `src/remote_path.rs` | percent-encoded remote paths |
| `src/config.rs` | settings file |
| `src/secrets.rs` | credential-store wrapper |
| `src/theme.rs` | CJK fonts, spacing, icons, formatting |

## Not done yet

- Recursive folder upload (dropping a folder uploads its top-level files)
- Drag files *out* to Explorer
- Copy / move between folders from the UI (the API supports both)
- Rate limiting, retry policy, resumable uploads
- Light-theme polish, i18n beyond Chinese
