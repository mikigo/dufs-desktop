<p align="center">
  <img src="assets/icon.png" width="112" alt="dufs-desktop">
</p>

<h1 align="center">dufs-desktop</h1>

<p align="center">
  dufs 服务器上的文件，用桌面资源管理器的方式操作。
</p>

<p align="center">
  <a href="#安装">安装</a> ·
  <a href="#功能">功能</a> ·
  <a href="#配置">配置</a> ·
  <a href="#构建">构建</a> ·
  <a href="#设计说明">设计说明</a>
</p>

---

![浅色主题下的文件列表](docs/screenshots/light.png)

## 简介

dufs-desktop 是一个基于 Rust 和 [egui](https://github.com/emilk/egui) 的桌面客户端，面向 [dufs](https://github.com/sigoden/dufs) 文件服务器。它通过 dufs 的 HTTP 接口读写文件，界面沿用桌面资源管理器的组织方式：左侧目录树、右侧文件列表、面包屑导航、右键菜单和快捷键。

它不依赖浏览器，因此可以直接调用系统能力：双击文件交给系统默认程序打开，认证信息存入系统凭据管理器。Windows 上文件图标取自 Windows shell；macOS 和 Linux 上先用内置字形，后续可接系统图标主题。

## 功能

### 浏览

- 多服务器管理。左上角下拉切换，每台服务器独立保存当前路径、浏览历史和展开的目录状态。
- 目录树懒加载。只有展开的目录才会发起请求。
- 面包屑地址栏。点击任意层级跳转；点击空白处切换为手动输入路径。
- 后退、前进、上一级，行为与资源管理器一致。
- 两种视图：详细列表（名称、修改时间、类型、大小）与图标网格。
- 点击表头排序，目录始终排在文件之前。

![图标视图](docs/screenshots/icons.png)

### 文件操作

- 双击目录进入；双击文件下载到本地暂存目录并用系统默认程序打开。
- 右键「下载」执行另存为，默认路径为系统下载目录，完成后提示保存位置并提供「打开所在文件夹」。
- 重命名、删除（带二次确认，列出将被删除的项目）、新建文件夹。
- 上传文件，或直接把文件拖入窗口。
- 当前目录递归搜索，需要服务端开启 `--allow-search`。
- 目录下载通过 dufs 的 `?zip` 由服务端打包，避免逐级遍历。

### 快捷键

| 按键 | 动作 |
|---|---|
| `F5` | 刷新 |
| `F2` | 重命名 |
| `Backspace` | 返回上级 |
| `Ctrl` + 单击（macOS 为 `⌘`） | 切换选中 |
| `Shift` + 单击 | 范围选择 |
| `Esc` | 关闭对话框 |

### 认证与网络

- HTTP Basic 认证。密码存入系统凭据管理器（Windows 凭据管理器 / macOS 钥匙串 / Linux Secret Service），配置文件中只保留 `save_password` 标记。
- 每台服务器可单独设置是否跳过 TLS 证书校验（用于自签证书）和是否使用系统代理。
- 默认不使用系统代理。局域网服务器经由公司代理会导致连接失败。
- 支持 dufs 的 `--path-prefix`，即在反向代理下部署在子路径的场景。
- TLS 后端按平台选择：Windows 用 SChannel，macOS 用 Security.framework，Linux 用 rustls。三者都支持「跳过证书校验」。

## 安装

每次构建都会产出全部平台、全部架构的包（见 `.github/workflows/build.yml`）：

| 平台 | 架构 | 包 |
|---|---|---|
| Windows | x86_64 / arm64 | `dufs-desktop-<ver>-windows-<arch>.zip`（内含 exe、README、LICENSE） |
| Linux | x86_64 / arm64 | `dufs-desktop-<ver>-linux-<arch>.tar.gz`、`dufs-desktop_<ver>_<debarch>.deb` |
| macOS | arm64 / x86_64 | `dufs-desktop-<ver>-macos-<arch>.dmg`（含 `.app`）、同名 `.tar.gz` |

- **Windows**：解压即用，运行时只依赖 Windows 自带的系统 DLL。
- **Linux**：`dpkg -i` 安装 deb（会注册菜单项和图标），或解压 tar.gz 后直接运行。运行需要 GL（Mesa）、X11 或 Wayland、`xdg-desktop-portal`（或 zenity，用于文件对话框）、以及 Secret Service（密码记忆）；界面中文需要安装 Noto Sans CJK 或文泉驿等中文字体。
- **macOS**：打开 dmg 拖入「应用程序」。包未做公证，首次打开需右键「打开」，或执行 `xattr -dr com.apple.quarantine /Applications/dufs-desktop.app`。

从源码构建：

```bat
build.bat release
```

产物位于 `build/dufs-desktop/release/dufs-desktop.exe`。在 Linux/macOS 上直接使用 rustup 工具链：

```sh
cargo build --release
```

打包脚本也可单独使用（CI 就是这么调的）：

```sh
# Linux：<out-dir> 里会得到 tar.gz 和 deb
bash packaging/linux/package.sh 0.1.0 build/dufs-desktop/release/dufs-desktop x86_64 dist

# macOS：<out-dir> 里会得到 dmg 和 tar.gz
bash packaging/macos/package.sh 0.1.0 build/dufs-desktop/release/dufs-desktop aarch64 dist
```

```powershell
# Windows
./packaging/windows/package.ps1 -Version 0.1.0 `
  -Binary build/dufs-desktop/release/dufs-desktop.exe -Arch x86_64 -OutDir dist
```

## 配置

配置文件位于系统配置目录下的 `dufs-desktop/config.json`：Windows 为 `%APPDATA%\dufs-desktop\config.json`，macOS 为 `~/Library/Application Support/dufs-desktop/config.json`，Linux 为 `~/.config/dufs-desktop/config.json`。也可以通过界面中的「设置」增删服务器。

```jsonc
{
  "servers": [
    {
      "name": "家里的 NAS",          // 留空则显示为 host:port
      "base_url": "http://192.168.1.20:5000",
      "path_prefix": "",            // dufs --path-prefix，不带斜杠
      "username": "admin",
      "save_password": true,        // 密码存于凭据管理器，不写入此处
      "skip_tls_verify": false,
      "use_proxy": false,           // 局域网服务器应保持 false
      "download_dir": "D:/Downloads/dufs"
    }
  ],
  "ui": { "theme": "system" },      // system | dark | light
  "temp_dir": ""                    // 双击打开的文件暂存目录；留空使用 ~/.dufs-desktop
}
```

![设置界面](docs/screenshots/settings.png)

窗口尺寸会被记住。如果记录的尺寸明显小于当前屏幕的合理默认值（例如旧版本遗留的小窗口），程序会忽略它，改用按屏幕工作区计算出的尺寸。

## 构建

需要 Rust 工具链。仓库内含 `envxx.toml`：

```bat
envxx sync
build.bat run
```

使用 rustup 的环境可以直接 `cargo build --release`。

Linux 构建需要一组图形开发头文件（CI 中已列出）。Debian/Ubuntu：

```sh
sudo apt-get install libgl1-mesa-dev libx11-dev libxcb1-dev \
  libxkbcommon-dev libwayland-dev libxkbcommon-x11-dev
```

不需要安装 OpenSSL 开发包：Linux 上 TLS 由 rustls 提供，其余平台用系统自带的 TLS。

### target-dir 固定为短路径

`.cargo/config.toml` 将 `target-dir` 指向一个很短的路径，原因是 GNU 工具链下的构建失败：

rustc 调用 `dlltool` 时会传入一个由输出路径拼成的 `--temp-prefix`。路径过长会超出 Windows
的文件名长度限制，`dlltool` 报出 `CreateProcess` 这类与实际原因无关的错误，导致所有依赖
`windows-sys` 的 crate 无法构建。使用短路径可以规避，无需额外的工具链配置。

另外，envxx 自带的 GNU 工具链里没有 `as.exe`，而 `dlltool` 需要它来汇编 import library。
如果构建时报 `dlltool ... CreateProcess` 且短路径已经生效，说明缺的是汇编器：把一个 MinGW
binutils（`as.exe`、`dlltool.exe` 及其依赖的 zlib 运行库）放进 PATH 即可。`build.bat`
中对此有注释说明，CI 使用 MSVC 工具链，不受影响。

### 应用图标

`build.rs` 不使用 `windres`（GNU 工具链不提供），而是直接生成 COFF 对象写入 PE 资源；
窗口图标则直接解码 `assets/icon.png` 后传给 eframe，三平台一致，不依赖任何外部脚本。
PE 资源只对 Windows 目标生成，其他平台直接跳过。

### 本地测试

```bat
dufs-service.bat
```

等价于 `dufs.exe .\sample-files -A`，开启全部权限，可以测试上传、删除和搜索。随后添加服务器
`http://127.0.0.1:5000`。`dufs.exe` 与 `sample-files/` 已在 git 中忽略。

## 设计说明

### 线程模型

网络请求不运行在 UI 线程。`worker.rs` 维护一个专门的分发线程和 tokio 运行时的命令队列，
UI 每帧通过 channel 发送命令并收集事件。传输任务独立调度，并有并发上限，避免批量上传时
阻塞目录浏览。

### 路径处理

远端路径由 `RemotePath` 类型表示，内部保存解码后的分段，输出时逐段做百分号编码。文件名中
的空格、`#`、`?` 以及中文都能正确往返，不会出现重复编码。

### 视觉系统

界面颜色由 `theme/tokens.rs` 定义两套调色板（浅色与深色），`theme/visuals.rs` 将其映射到
egui 的 `Visuals`。没有改写的组件（菜单、提示、滚动条）因此不会残留 egui 默认的蓝色。

工具栏图标由 `theme/icons.rs` 以 16×16 网格绘制，而不是使用字符或 emoji。不同字体的箭头、
加号、垃圾桶字形在粗细和基线上并不一致，绘制图标在任意 DPI 下保持统一。

### 系统集成

- 文件图标：Windows 上由 `SHGetFileInfoW` 按扩展名查询系统图标，按扩展名缓存为纹理。安装了 7-Zip 后，`.7z` 会显示 7-Zip 的图标。macOS/Linux 暂用内置字形。
- 打开文件：Windows 用 `ShellExecuteW`，macOS 用 `open`，Linux 用 `xdg-open`，都交给系统默认程序。
- 保存后定位：Windows 用 `explorer /select,` 选中文件；macOS 用 `open -R`；Linux 打开所在文件夹。
- 字体：Windows 用 Segoe UI + 微软雅黑，macOS 用系统无衬线 + PingFang，Linux 用 DejaVu + Noto Sans CJK；同时启用 eframe 的 `system_fonts` 作为兜底，缺字体时仍能显示中文。

### dufs 接口中的若干行为

以下行为经 dufs 0.47 实测确认，客户端据此实现：

- `GET /path/?json` 返回该目录对当前用户的权限（`allow_upload`、`allow_delete` 等），
  无需单独的权限探测请求。
- 目录不存在时仍返回 `200`，需检查 `dir_exists` 字段。
- `?q=term` 为递归搜索，返回相对于请求根目录的路径。
- `MKCOL` 与 `PUT` 会自动创建父目录。
- `MOVE` 与 `COPY` 要求 `Destination` 为绝对 URL。`MOVE` 会静默覆盖目标，
  `Overwrite: F` 无效，因此客户端在移动前先检查目标是否存在。
- `--path-prefix` 必须不带斜杠（`files`，而非 `/files`），否则服务端返回 `400`。

## 项目结构

| 文件 | 职责 |
|---|---|
| `src/api.rs` | dufs HTTP 客户端、错误类型、流式传输 |
| `src/worker.rs` | 后台线程与 tokio，处理网络命令与事件 |
| `src/state.rs` | 服务器状态、目录树、列表、排序与选择 |
| `src/app.rs` | egui 界面：工具栏、树、列表、图标视图、对话框、传输队列 |
| `src/remote_path.rs` | 百分号编码的远端路径 |
| `src/icons.rs` | 系统文件图标查询与缓存 |
| `src/shell.rs` | 打开文件、在文件管理器中定位 |
| `src/config.rs` | 配置读写 |
| `src/secrets.rs` | 系统凭据管理器封装 |
| `src/theme/` | 颜色、间距、字体、绘制图标 |
| `build.rs` | 将图标与版本信息写入 Windows PE 资源 |
| `packaging/` | Linux/macOS/Windows 打包脚本与 desktop 文件 |

约 7k 行 Rust，47 个单元测试覆盖路径编码、配置解析、自然排序、选择逻辑、图标查找和
shell 辅助函数。

## 已知限制

- 递归上传目录尚未实现，拖入文件夹时只上传其顶层文件。
- 暂不支持从窗口向外拖拽文件到文件管理器。
- 界面内的复制和移动尚未提供（接口已支持）。
- 无断点续传、限速和失败重试。
- 目前只有中文界面。
- macOS 与 Linux 的文件类型图标仍使用内置字形，未接入系统图标主题。
- macOS 包未签名、未公证，首次打开需手动放行。
- Windows arm64、Linux arm64、macOS x86_64 由 CI 交叉构建，尚未在真机上做完整回归。

## 参与开发

欢迎提交 issue 和 pull request。提交前请确保 `cargo test` 与 `cargo clippy` 通过。

## License

MIT
