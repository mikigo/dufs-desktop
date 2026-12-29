<p align="center">
  <img src="assets/icon.png" width="112" alt="dufs-desktop">
</p>

<h1 align="center">dufs-desktop</h1>

<p align="center">
  <strong>dufs 服务器上的文件，像本地文件一样操作。</strong><br>
  <sub>基于 Rust 与 <a href="https://github.com/emilk/egui">egui</a> 的桌面客户端，面向
  <a href="https://github.com/sigoden/dufs">dufs</a> 文件服务器。</sub>
</p>

<p align="center">
  <a href="README.md">English</a>
</p>

![浅色主题下的文件列表](assets/light.png)

## 功能

- **多服务器**：快速切换，每台服务器独立保存当前路径、浏览历史与目录展开状态。
- **界面语言**：中文 / 英文，设置中切换，默认英文。
- **浏览**：目录树按需加载；面包屑支持点击跳转和手动输入；列表与图标两种视图；表头排序，目录始终排在文件之前。
- **选择**：拖动框选（拖到列表边缘自动滚动，拖出可视区域的行保持选中）；`Ctrl`/`Shift` + 拖动追加；单击空白处清空选择；在选中项上右键保留整组选择，删除、移动、下载都作用于全部选中项。
- **文件操作**：双击打开；另存为、删除（二次确认）、新建文件夹；移动与重命名（一个对话框，输入名称即重命名，输入路径即移动）；上传与拖放（文件夹保持目录结构，可为指定目录开启同名文件自动备份；备份目录 `/backup` 下的文件禁止移动和删除）；递归搜索；目录下载由服务端打包为 zip。
- **操作入口**：工具栏与右键菜单提供同一组动作（打开、下载、复制链接、删除、移动、全选），选中项上右键保留整组选择，批量操作作用于全部选中项。
- **系统集成**：文件交给系统默认程序打开；密码存入系统凭据管理器；文件图标取自系统 shell（Windows）；临时目录可按天数自动清理旧文件。
- **网络**：HTTP Basic 认证；按服务器配置 TLS 证书校验与系统代理；支持 `--path-prefix` 子路径部署。

### 快捷键

| 按键 | 动作 |
|---|---|
| `F5` | 刷新 |
| `F2` | 移动 / 重命名（输入新名称即重命名，输入路径即移动） |
| `Delete` | 删除选中项 |
| `Ctrl` + `A` | 全选 |
| `Backspace` | 返回上级 |
| `Ctrl` + 单击 | 切换选中 |
| `Shift` + 单击 | 范围选择 |
| 拖动 | 框选；`Ctrl`/`Shift` + 拖动追加 |
| `Esc` | 关闭对话框；取消进行中的框选 |

![图标视图](assets/icons.png)

## 安装

到 [Releases](https://github.com/mikigo/dufs-desktop/releases) 页面下载对应平台的包，
选最新版本（`Latest`），在 `Assets` 里按系统与架构挑选：

| 平台 | 架构 | 下载哪个文件 |
|---|---|---|
| Windows | x86_64（绝大多数 Intel/AMD） | `dufs-desktop-<ver>-windows-x86_64.zip` |
| Windows | arm64 | `dufs-desktop-<ver>-windows-aarch64.zip` |
| Linux | x86_64 | `dufs-desktop_<ver>_amd64.deb` 或 `dufs-desktop-<ver>-linux-x86_64.tar.gz` |
| Linux | arm64 | `dufs-desktop_<ver>_arm64.deb` 或 `dufs-desktop-<ver>-linux-aarch64.tar.gz` |
| macOS | Apple 芯片（M1 及以后） | `dufs-desktop-<ver>-macos-aarch64.dmg` |
| macOS | Intel | `dufs-desktop-<ver>-macos-x86_64.dmg` |

macOS 的 Release 里也有 `.tar.gz`（内容是同一个 `.app`），不想用 dmg 时可以取它。

> 不确定 CPU 架构时：Windows 在「设置 → 系统 → 关于」看「系统类型」；macOS 在
> 「关于本机」看芯片一栏；Linux 执行 `uname -m`（`x86_64` 或 `aarch64`）。

各平台安装方式：

- **Windows**：解压即用，运行时只依赖系统 DLL。首次运行若被 SmartScreen 拦截，
  点「更多信息 → 仍要运行」。
- **Linux**：`sudo dpkg -i dufs-desktop_<ver>_amd64.deb` 安装（注册菜单项与图标），
  或解压 tar.gz 后直接运行其中的 `dufs-desktop`。需要 GL（Mesa）、X11 或 Wayland、
  `xdg-desktop-portal`（文件对话框）、Secret Service（密码记忆），以及中文字体
  （Noto Sans CJK 或文泉驿）。
- **macOS**：打开 dmg 拖入「应用程序」。包未签名公证，首次打开需右键「打开」，
  或执行 `xattr -dr com.apple.quarantine /Applications/dufs-desktop.app`。

## 从源码构建

```sh
cargo build --release
```

Windows 的 `x86_64-pc-windows-gnu` 目标有一个前提：`windows-sys` 依赖用
`#[link(kind = "raw-dylib")]` 声明系统 DLL，rustc 会调用 `dlltool` 生成导入库，
而 `dlltool` 又需要汇编器 `as`。envxx/rustup 分发的 GNU 工具链只带 `dlltool`
不带 `as`，因此这三个工具必须能在 PATH 中找到：`as.exe`、`dlltool.exe`、`ld.exe`
（以及它们依赖的 `libz-1.dll`、`zlib1.dll`、`libzlibwapi.dll`、`libintl-8.dll`、
`libzstd.dll`、`libiconv-2.dll`）。缺少这些依赖时，工具会以 `0xc000007b` 或
“CreateProcess” 失败，rustc 也可能只报缺少 `*_imports.lib`，看不出真正原因。
后三个 DLL 在 Git for Windows 的 `C:\Program Files\Git\ucrt64\bin` 下。

把它们放到 Rust 工具链目录下（例如
`%USERPROFILE%\.envxx\runtime\rust\<ver>\tools\binutils`）并加入 PATH 即可。
仓库里的 `build.bat` 会把该目录（以及提供上述 DLL 的 Git `ucrt64\bin`）加进
构建期间的 PATH，因此 `build.bat --release` 在 cmd 和 PowerShell 里都能用。
另一种做法是把 `as.exe`、`dlltool.exe` 和上述 DLL 直接复制进 Rust 工具链自己的
`bin` 目录（它本来就在 PATH 里），这样直接 `cargo build` 即可；但工具链升级后
需要重新复制。

## 配置

配置文件位于系统配置目录：

| 平台 | 路径 |
|---|---|
| Windows | `%APPDATA%\dufs-desktop\config.json` |
| macOS | `~/Library/Application Support/dufs-desktop/config.json` |
| Linux | `~/.config/dufs-desktop/config.json` |

也可以通过界面中的「设置」增删服务器。

```jsonc
{
  "servers": [
    {
      "name": "家里的 NAS",          // 留空则显示为 host:port
      "base_url": "http://192.168.1.20:5000",
      "path_prefix": "",            // dufs --path-prefix，不带斜杠
      "username": "admin",
      "save_password": true,        // 密码存于系统凭据管理器，不写入此处
      "skip_tls_verify": false,     // 自签证书时改为 true
      "use_proxy": false,           // 局域网服务器应保持 false
      "download_dir": "D:/Downloads/dufs",
      "upload_backup_dirs": ["/photos", "/folder1"]  // 这些目录下上传同名文件时先服务端备份
    }
  ],
  "ui": {
    "theme": "system",              // system | dark | light
    "language": "en",               // en | zh，默认 en
    "view": "list",                 // list | icons
    "sidebar_width": 240            // 目录树宽度（点），160-480
  },
  "temp_dir": "",                   // 双击打开文件的暂存目录；留空为 ~/.dufs-desktop
  "temp_cleanup": {
    "enabled": false,               // 自动删除临时目录中的旧文件（默认关闭）
    "days": 7                       // 删除多少天前的文件
  }
}
```

自动清理只作用于 `temp_dir` 下的暂存文件，不会触碰下载目录；启动时执行一次，之后每打开一个文件至多每小时再执行一次。`days` 小于 1 时不删除任何文件。

## 常见问题

**启动时提示图形初始化失败，或出现 `PainterError(egui_glow requires opengl 2.0+)`。**

这是本机没有可用的 OpenGL 2.0。Windows 在缺少显卡驱动时会退回系统自带的
软件渲染器，它只报告 `OpenGL 1.1.0`；远程桌面、部分虚拟机和刚重装未装驱动的
机器都会这样。现在的版本启动时会先探测 OpenGL 版本：够 2.0 就用 OpenGL
（体积小、启动快），否则自动改用 wgpu（Direct3D 12 / Vulkan）。两个后端都不可用
时，程序会弹出对话框说明原因，而不是一声不响地退出。

排查顺序：安装或重装显卡驱动（远程桌面里请确认已启用 GPU 加速 / RemoteFX），
然后重启程序。想手动指定后端，可以设置环境变量：

```sh
# Windows (cmd)
set DUFS_DESKTOP_RENDERER=wgpu
# Windows (PowerShell)
$env:DUFS_DESKTOP_RENDERER = "wgpu"
# Linux / macOS
DUFS_DESKTOP_RENDERER=wgpu ./dufs-desktop
```

取值 `glow`（OpenGL）或 `wgpu`（Direct3D 12 / Vulkan / Metal）；不设置则自动判断。
