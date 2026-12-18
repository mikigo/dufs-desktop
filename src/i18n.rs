//! UI strings in English and Chinese.
//!
//! Strings are fields of [`Strings`] rather than looked up by key: a missing
//! translation is then a compile error, and there is no table to drift out of
//! sync. Messages with placeholders are methods, which keeps word order free
//! to differ between languages.
//!
//! The active language is a process-wide atomic so widgets can read it
//! without threading an `&App` through every helper. It is set once at
//! startup and again when the user changes it in settings.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    En,
    Zh,
}

impl Lang {
    /// Serialised form used by `UiConfig::language`.
    pub fn as_config(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Zh => "zh",
        }
    }

    /// Inverse of [`Self::as_config`]; unknown values fall back to English.
    pub fn from_config(value: &str) -> Self {
        match value {
            "zh" => Lang::Zh,
            _ => Lang::En,
        }
    }

    fn index(self) -> u8 {
        match self {
            Lang::En => 0,
            Lang::Zh => 1,
        }
    }

    fn from_index(i: u8) -> Self {
        match i {
            1 => Lang::Zh,
            _ => Lang::En,
        }
    }
}

static ACTIVE: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(lang: Lang) {
    ACTIVE.store(lang.index(), Ordering::Relaxed);
}

pub fn lang() -> Lang {
    Lang::from_index(ACTIVE.load(Ordering::Relaxed))
}

/// The strings for the active language.
pub fn t() -> &'static Strings {
    match lang() {
        Lang::En => &EN,
        Lang::Zh => &ZH,
    }
}

/// All UI text.
///
/// Field names are short and grouped by surface. Templated messages are the
/// methods below the fields.
pub struct Strings {
    // ---- generic ----
    pub cancel: &'static str,
    pub save: &'static str,
    pub close: &'static str,
    pub delete: &'static str,
    pub open: &'static str,
    pub download: &'static str,
    pub download_zip: &'static str,
    pub copy_link: &'static str,
    pub copy_link_hint: &'static str,
    pub move_item: &'static str,
    pub move_rename: &'static str,
    pub retry: &'static str,
    pub overwrite: &'static str,

    // ---- top bar ----
    pub settings: &'static str,
    pub no_server: &'static str,
    pub add_server_dots: &'static str,
    pub edit_current_server: &'static str,
    pub back: &'static str,
    pub forward: &'static str,
    pub refresh: &'static str,
    pub refresh_f5: &'static str,
    pub address_hint: &'static str,
    pub search_hint: &'static str,
    pub search_disabled: &'static str,
    pub clear_search: &'static str,

    // ---- status bar ----
    pub anonymous: &'static str,
    pub connecting: &'static str,
    pub disconnected: &'static str,
    pub add_server_first: &'static str,
    pub open_containing_folder: &'static str,
    pub reveal_hint: &'static str,
    pub done: &'static str,
    pub cancel_hint: &'static str,
    pub uploading: &'static str,
    pub downloading: &'static str,
    pub more_transfers: &'static str,

    // ---- tree ----
    /// Heading of the left-hand tree panel.
    pub navigation: &'static str,
    pub no_servers: &'static str,
    pub browse_after_connect: &'static str,

    // ---- toolbar ----
    pub upload: &'static str,
    pub upload_hint: &'static str,
    pub new_folder: &'static str,
    pub toolbar_new_folder_hint: &'static str,
    pub delete_hint: &'static str,
    pub move_hint: &'static str,
    pub download_hint: &'static str,
    pub readonly: &'static str,
    pub switch_to_icons: &'static str,
    pub switch_to_list: &'static str,
    pub loading: &'static str,

    // ---- context menu ----
    pub select_all: &'static str,

    // ---- empty state ----
    pub no_servers_heading: &'static str,
    pub no_servers_body: &'static str,
    pub retry_connect: &'static str,

    // ---- table ----
    pub col_name: &'static str,
    pub col_mtime: &'static str,
    pub col_type: &'static str,
    pub col_size: &'static str,
    pub file: &'static str,
    pub folder: &'static str,
    /// Suffix on an extension when the shell has no type name, e.g. "文件".
    // ---- search results ----
    pub search_results: &'static str,
    pub open_containing_dir: &'static str,

    // ---- settings window ----
    pub settings_title: &'static str,
    pub unsaved_changes: &'static str,
    pub settings_saved: &'static str,
    pub tab_appearance: &'static str,
    pub tab_files: &'static str,
    pub tab_servers: &'static str,
    pub tab_about: &'static str,
    pub settings_language: &'static str,
    pub settings_language_hint: &'static str,
    pub language_en: &'static str,
    pub language_zh: &'static str,
    pub settings_theme: &'static str,
    pub settings_theme_hint: &'static str,
    pub theme_system: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub settings_view: &'static str,
    pub settings_view_hint: &'static str,
    pub view_list: &'static str,
    pub view_icons: &'static str,
    pub temp_dir: &'static str,
    pub temp_dir_hint: &'static str,
    pub browse: &'static str,
    pub auto_cleanup: &'static str,
    pub delete_older_than: &'static str,
    /// Trails the day count in Chinese ("的文件"); empty in English, where
    /// the unit already reads after the number.
    pub delete_older_than_after: &'static str,
    pub days: &'static str,
    pub clean_now: &'static str,
    pub clean_now_hint: &'static str,
    pub cleanup_scope: &'static str,
    pub download_dir: &'static str,
    pub download_dir_hint: &'static str,
    pub servers_section_hint: &'static str,
    pub no_servers_yet: &'static str,
    pub writable: &'static str,
    pub edit: &'static str,
    pub tagline: &'static str,
    pub config_file: &'static str,
    pub config_dir_missing: &'static str,

    // ---- dialogs ----
    pub add_server_title: &'static str,
    pub add_server_hint: &'static str,
    pub edit_server_title: &'static str,
    pub edit_server_hint: &'static str,
    pub test_connection: &'static str,
    pub new_folder_hint: &'static str,
    pub create: &'static str,
    pub folder_name: &'static str,
    pub move_rename_title: &'static str,
    pub move_title: &'static str,
    pub move_one_hint: &'static str,
    pub move_many_hint: &'static str,
    pub move_one_placeholder: &'static str,
    pub move_many_placeholder: &'static str,
    pub overwrite_existing: &'static str,
    pub confirm_delete_title: &'static str,
    pub confirm_delete_hint: &'static str,
    pub exists_title: &'static str,
    pub exists_hint: &'static str,
    pub remote_exists_title: &'static str,
    pub remote_exists_hint: &'static str,
    pub name: &'static str,
    pub name_placeholder: &'static str,
    pub name_hint: &'static str,
    pub address: &'static str,
    pub path_prefix: &'static str,
    pub path_prefix_hint: &'static str,
    pub username: &'static str,
    pub password: &'static str,
    pub skip_tls: &'static str,
    pub use_proxy: &'static str,
    pub backup_dirs_label: &'static str,
    pub backup_dirs_placeholder: &'static str,
    pub backup_dirs_hint: &'static str,
    pub protected_path: &'static str,
    pub test_root_missing: &'static str,
    /// Prefix for a failed connection test; `{0}` is the client's error.
    pub test_failed_prefix: &'static str,
    pub testing_connection: &'static str,

    // ---- errors ----
    pub err_not_connected: &'static str,
    pub err_cancelled: &'static str,
    pub err_unauthorized: &'static str,
    pub err_forbidden: &'static str,
    pub err_not_found: &'static str,
    pub err_bad_prefix: &'static str,
    pub err_status: &'static str,
    pub err_network: &'static str,
    pub err_io: &'static str,
    pub err_parse: &'static str,
    pub shell_open_failed: &'static str,
}

impl Strings {
    // ---- templated messages ----

    pub fn user(&self, user: &str) -> String {
        match lang() {
            Lang::En => format!("User {user}"),
            Lang::Zh => format!("用户 {user}"),
        }
    }

    pub fn items(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("{n} items"),
            Lang::Zh => format!("{n} 个项目"),
        }
    }

    pub fn selected(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("{n} selected"),
            Lang::Zh => format!("已选择 {n} 项"),
        }
    }

    pub fn connect_failed(&self, msg: &str) -> String {
        match lang() {
            Lang::En => format!("Connection failed: {msg}"),
            Lang::Zh => format!("连接失败：{msg}"),
        }
    }

    pub fn failed(&self, msg: &str) -> String {
        match lang() {
            Lang::En => format!("Failed: {msg}"),
            Lang::Zh => format!("失败：{msg}"),
        }
    }

    pub fn saved_to(&self, path: &str) -> String {
        match lang() {
            Lang::En => format!("Saved to {path}"),
            Lang::Zh => format!("已保存到 {path}"),
        }
    }

    pub fn cant_open_file(&self, e: &str) -> String {
        match lang() {
            Lang::En => format!("Could not open file: {e}"),
            Lang::Zh => format!("无法打开文件：{e}"),
        }
    }

    pub fn cant_open_folder(&self, e: &str) -> String {
        match lang() {
            Lang::En => format!("Could not open folder: {e}"),
            Lang::Zh => format!("无法打开文件夹：{e}"),
        }
    }

    pub fn copied_link(&self, url: &str) -> String {
        match lang() {
            Lang::En => format!("Link copied {url}"),
            Lang::Zh => format!("已复制链接 {url}"),
        }
    }

    pub fn opening(&self, name: &str) -> String {
        match lang() {
            Lang::En => format!("Opening {name}"),
            Lang::Zh => format!("正在打开 {name}"),
        }
    }

    pub fn moved(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("Moved {n} items"),
            Lang::Zh => format!("已移动 {n} 项"),
        }
    }

    pub fn also_failed(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!(" ({n} failed)"),
            Lang::Zh => format!("（共 {n} 项失败）"),
        }
    }

    pub fn exists_not_overwritten(&self, name: &str) -> String {
        match lang() {
            Lang::En => format!("{name} already exists; left untouched"),
            Lang::Zh => format!("{name} 已存在，未覆盖"),
        }
    }

    pub fn save_config_failed(&self, e: &str) -> String {
        match lang() {
            Lang::En => format!("Could not save settings to {e} (check that the file is writable)"),
            Lang::Zh => format!("无法写入配置文件 {e}（请检查文件是否可写）"),
        }
    }

    pub fn queued_downloads(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("Queued {n} items for download"),
            Lang::Zh => format!("已加入下载队列：{n} 项"),
        }
    }

    pub fn queued_uploads(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("Queued {n} files for upload"),
            Lang::Zh => format!("已加入上传队列：{n} 个文件"),
        }
    }

    pub fn no_files_in_folder(&self, folder: &str) -> String {
        match lang() {
            Lang::En => format!("No files to upload in {folder}"),
            Lang::Zh => format!("文件夹 {folder} 中没有可上传的文件"),
        }
    }

    pub fn download_n(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("Download {n} items…"),
            Lang::Zh => format!("下载 {n} 项…"),
        }
    }

    pub fn cleanup_done(&self, n: usize, freed: &str) -> String {
        match lang() {
            Lang::En => format!("Cleaned temporary files: {n} deleted, {freed} freed"),
            Lang::Zh => format!("已清理临时目录：{n} 个文件，释放 {freed}"),
        }
    }

    pub fn cleanup_failed(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("{n} files could not be deleted (still in use?)"),
            Lang::Zh => format!("{n} 个文件无法删除（可能仍被占用）"),
        }
    }

    pub fn temp_dir_placeholder(&self, default: &str) -> String {
        match lang() {
            Lang::En => format!("Empty uses {default}"),
            Lang::Zh => format!("留空则使用 {default}"),
        }
    }

    pub fn currently_using(&self, path: &str) -> String {
        match lang() {
            Lang::En => format!("Currently using: {path}"),
            Lang::Zh => format!("当前使用：{path}"),
        }
    }

    pub fn version(&self, v: &str) -> String {
        match lang() {
            Lang::En => format!("Version {v}"),
            Lang::Zh => format!("版本 {v}"),
        }
    }

    pub fn current_dir(&self, path: &str) -> String {
        match lang() {
            Lang::En => format!("Current folder: {path}"),
            Lang::Zh => format!("当前目录：{path}"),
        }
    }

    pub fn will_delete(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("{n} items will be deleted:"),
            Lang::Zh => format!("将删除 {n} 个项目："),
        }
    }

    pub fn and_more(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("  …and {n} more"),
            Lang::Zh => format!("  …还有 {n} 个"),
        }
    }

    pub fn n_exist(&self, n: usize) -> String {
        match lang() {
            Lang::En => format!("{n} items already exist:"),
            Lang::Zh => format!("{n} 个同名项目已存在："),
        }
    }

    pub fn remember_password(&self) -> String {
        match lang() {
            Lang::En => format!("Remember password ({})", crate::secrets::store_label()),
            Lang::Zh => format!("记住密码（{}）", crate::secrets::store_label()),
        }
    }

    pub fn connect_ok(&self, upload: bool, delete: bool, search: bool) -> String {
        let yes = |b: bool| match (lang(), b) {
            (Lang::En, true) => "yes",
            (Lang::En, false) => "no",
            (Lang::Zh, true) => "是",
            (Lang::Zh, false) => "否",
        };
        match lang() {
            Lang::En => format!(
                "Connected: upload={}, delete={}, search={}",
                yes(upload),
                yes(delete),
                yes(search)
            ),
            Lang::Zh => format!(
                "连接成功：可上传={}，可删除={}，可搜索={}",
                yes(upload),
                yes(delete),
                yes(search)
            ),
        }
    }

    /// A connection test failed; `e` is the error the client produced.
    pub fn test_failed(&self, e: &str) -> String {
        self.test_failed_prefix.replace("{0}", e)
    }

    pub fn backup_failed(&self, path: &str, e: &str) -> String {
        match lang() {
            Lang::En => format!("Backup to {path} failed, upload aborted: {e}"),
            Lang::Zh => format!("备份到 {path} 失败，已中止上传：{e}"),
        }
    }

    pub fn more_transfers(&self, n: usize) -> String {
        self.more_transfers.replace("{n}", &n.to_string())
    }

    pub fn upload_done(&self, name: &str) -> String {
        match lang() {
            Lang::En => format!("Uploaded {name}"),
            Lang::Zh => format!("已上传 {name}"),
        }
    }

    /// Upload finished, and the previous file was backed up first.
    pub fn upload_done_backed_up(&self, name: &str, backup: &str) -> String {
        match lang() {
            Lang::En => format!("Uploaded {name} (previous version backed up to {backup})"),
            Lang::Zh => format!("已上传 {name}（原文件已备份到 {backup}）"),
        }
    }

    /// Text on the overlay shown while files are dragged over the window.
    pub fn drop_to_upload(&self, n: usize) -> String {
        match lang() {
            Lang::En => match n {
                1 => "Drop to upload 1 item".to_owned(),
                n => format!("Drop to upload {n} items"),
            },
            Lang::Zh => format!("松开即可上传 {n} 个项目"),
        }
    }

    pub fn type_label_suffix(&self, ext: &str) -> String {
        match lang() {
            Lang::En => format!("{} file", ext.to_uppercase()),
            Lang::Zh => format!("{} 文件", ext.to_uppercase()),
        }
    }
}

pub static EN: Strings = Strings {
    cancel: "Cancel",
    save: "Save",
    close: "Close",
    delete: "Delete",
    open: "Open",
    download: "Download",
    download_zip: "Download as ZIP",
    copy_link: "Copy link",
    copy_link_hint: "Copy this item's URL to the clipboard",
    move_item: "Move",
    move_rename: "Move / Rename",
    retry: "Retry",
    overwrite: "Overwrite",

    settings: "Settings",
    no_server: "No server",
    add_server_dots: "＋ Add server…",
    edit_current_server: "Edit current server…",
    back: "Back",
    forward: "Forward",
    refresh: "Refresh",
    refresh_f5: "Refresh (F5)",
    address_hint: "Type a path and press Enter, e.g. /media/movies",
    search_hint: "Search this folder…",
    search_disabled: "Search is disabled on this server",
    clear_search: "Clear search",

    anonymous: "Anonymous access",
    connecting: "Connecting…",
    disconnected: "Not connected",
    add_server_first: "Add a dufs server first",
    open_containing_folder: "Open containing folder",
    reveal_hint: "Show this file in the file manager",
    done: "Done",
    cancel_hint: "Cancel",
    uploading: "Uploading",
    downloading: "Downloading",
    more_transfers: "and {n} more",

    navigation: "Navigation",
    no_servers: "No servers",
    browse_after_connect: "Connect to browse folders",

    upload: "Upload",
    upload_hint: "Upload files",
    new_folder: "New folder",
    toolbar_new_folder_hint: "Create a folder in the current directory",
    delete_hint: "Delete selected items",
    move_hint: "Move or rename selected items",
    download_hint: "Download the selected items",
    readonly: "Read-only",
    switch_to_icons: "Switch to icon view",
    switch_to_list: "Switch to list view",
    loading: "Loading…",

    select_all: "Select all",

    no_servers_heading: "No servers yet",
    no_servers_body: "Add a dufs server address to start browsing.",
    retry_connect: "Reconnect",

    col_name: "Name",
    col_mtime: "Modified",
    col_type: "Type",
    col_size: "Size",
    file: "File",
    folder: "Folder",

    search_results: "Search results",
    open_containing_dir: "Open containing folder",

    settings_title: "Settings",
    unsaved_changes: "Unsaved changes",
    settings_saved: "Settings saved",
    tab_appearance: "Appearance",
    tab_files: "Files",
    tab_servers: "Servers",
    tab_about: "About",
    settings_language: "Language",
    settings_language_hint: "Language used by the interface.",
    language_en: "English",
    language_zh: "中文",
    settings_theme: "Theme",
    settings_theme_hint: "Follows the operating system in System mode.",
    theme_system: "System",
    theme_dark: "Dark",
    theme_light: "Light",
    settings_view: "View",
    settings_view_hint: "How the file list is shown by default.",
    view_list: "List",
    view_icons: "Icons",
    temp_dir: "Temporary folder",
    temp_dir_hint: "Double-clicked files are downloaded here before the system opens them.",
    browse: "Browse…",
    auto_cleanup: "Automatically delete old files in the temporary folder",
    delete_older_than: "Delete files older than",
    delete_older_than_after: "",
    days: " days",
    clean_now: "Clean now",
    clean_now_hint: "Run one cleanup with the current settings; files in use are skipped",
    cleanup_scope: "Only files this app staged in the temporary folder are removed; the download folder is untouched.",
    download_dir: "Download folder",
    download_dir_hint: "Default location for the Save-as dialog of the Download action; follows the system Downloads folder.",
    servers_section_hint: "Click a card to switch; the buttons on the right edit or delete.",
    no_servers_yet: "No servers yet.",
    writable: "Writable",
    edit: "Edit",
    tagline: "Use files on a dufs server as if they were local.",
    config_file: "Config file",
    config_dir_missing: "(config directory not found)",

    add_server_title: "Add server",
    add_server_hint: "Enter the dufs server address and credentials.",
    edit_server_title: "Edit server",
    edit_server_hint: "The connection is re-established after saving.",
    test_connection: "Test connection",
    new_folder_hint: "Create a new folder in the current directory.",
    create: "Create",
    folder_name: "Folder name",
    move_rename_title: "Move / Rename",
    move_title: "Move",
    move_one_hint: "Type a new name, or a full path starting with /.",
    move_many_hint: "Type the target folder; the selected items are moved into it.",
    move_one_placeholder: "New name or /absolute/path",
    move_many_placeholder: "Target folder or /absolute/path",
    overwrite_existing: "Overwrite if it already exists",
    confirm_delete_title: "Confirm delete",
    confirm_delete_hint: "Deleting on the server cannot be undone.",
    exists_title: "Already exists",
    exists_hint: "Existing contents will be replaced.",
    remote_exists_title: "A file with this name already exists",
    remote_exists_hint: "Existing contents will be replaced.",
    name: "Name",
    name_placeholder: "Empty uses the address, e.g. 192.168.1.20:5000",
    name_hint: "Display name only; falls back to the server address",
    address: "Address",
    path_prefix: "Path prefix",
    path_prefix_hint: "dufs --path-prefix, e.g. files, without slashes",
    username: "Username",
    password: "Password",
    skip_tls: "Skip HTTPS certificate check (self-signed)",
    use_proxy: "Use system proxy (usually off for LAN)",
    backup_dirs_label: "Backup folders",
    backup_dirs_placeholder: "/photos
/folder1",
    backup_dirs_hint: "One folder per line. When an upload would overwrite an existing file under one of them, the old file is copied to /backup/<path> first.",
    protected_path: "Backup files are read-only: move and delete are disabled under /backup",
    test_root_missing: "Server reachable, but the root folder does not exist",
    test_failed_prefix: "Connection failed: {0}",
    testing_connection: "Testing connection…",

    err_not_connected: "Not connected",
    err_cancelled: "Cancelled",
    err_unauthorized: "Not signed in, or wrong username/password",
    err_forbidden: "Permission denied: this folder is read-only on the server",
    err_not_found: "Path not found",
    err_bad_prefix: "Invalid server address or path prefix (HTTP 400)",
    err_status: "Server returned {0}: {1}",
    err_network: "Network error: {0}",
    err_io: "Local file read/write failed: {0}",
    err_parse: "Could not parse the server response: {0}",
    shell_open_failed: "ShellExecute returned {rc} (no associated app?)",
};

pub static ZH: Strings = Strings {
    cancel: "取消",
    save: "保存",
    close: "关闭",
    delete: "删除",
    open: "打开",
    download: "下载",
    download_zip: "下载为 ZIP",
    copy_link: "复制链接",
    copy_link_hint: "把该项目的链接复制到剪贴板",
    move_item: "移动",
    move_rename: "移动 / 重命名",
    retry: "重试",
    overwrite: "覆盖",

    settings: "设置",
    no_server: "未添加服务器",
    add_server_dots: "＋ 添加服务器…",
    edit_current_server: "编辑当前服务器…",
    back: "后退",
    forward: "前进",
    refresh: "刷新",
    refresh_f5: "刷新 (F5)",
    address_hint: "输入路径后回车，例如 /media/movies",
    search_hint: "搜索当前目录…",
    search_disabled: "服务器未开启搜索",
    clear_search: "清除搜索",

    anonymous: "匿名访问",
    connecting: "正在连接…",
    disconnected: "未连接",
    add_server_first: "请先添加一个 dufs 服务器",
    open_containing_folder: "打开所在文件夹",
    reveal_hint: "在文件管理器中定位该文件",
    done: "完成",
    cancel_hint: "取消",
    uploading: "正在上传",
    downloading: "正在下载",
    more_transfers: "另有 {n} 个",

    navigation: "导航",
    no_servers: "没有服务器",
    browse_after_connect: "连接后可浏览目录",

    upload: "上传",
    upload_hint: "上传文件",
    new_folder: "新建文件夹",
    toolbar_new_folder_hint: "在当前目录新建文件夹",
    delete_hint: "删除选中项",
    move_hint: "移动或重命名选中项",
    download_hint: "下载选中项",
    readonly: "只读",
    switch_to_icons: "切换到图标视图",
    switch_to_list: "切换到列表视图",
    loading: "正在加载…",

    select_all: "全选",

    no_servers_heading: "还没有服务器",
    no_servers_body: "添加一个 dufs 服务器地址开始浏览。",
    retry_connect: "重试连接",

    col_name: "名称",
    col_mtime: "修改时间",
    col_type: "类型",
    col_size: "大小",
    file: "文件",
    folder: "文件夹",

    search_results: "搜索结果",
    open_containing_dir: "打开所在目录",

    settings_title: "设置",
    unsaved_changes: "有未保存的更改",
    settings_saved: "设置已保存",
    tab_appearance: "外观",
    tab_files: "文件",
    tab_servers: "服务器",
    tab_about: "关于",
    settings_language: "语言",
    settings_language_hint: "界面使用的语言。",
    language_en: "English",
    language_zh: "中文",
    settings_theme: "主题",
    settings_theme_hint: "界面配色。跟随系统会随操作系统的深浅色切换。",
    theme_system: "跟随系统",
    theme_dark: "深色",
    theme_light: "浅色",
    settings_view: "视图",
    settings_view_hint: "文件列表默认以哪种方式展示。",
    view_list: "列表",
    view_icons: "图标",
    temp_dir: "临时目录",
    temp_dir_hint: "双击文件时先下载到这里，再用系统程序打开。",
    browse: "浏览…",
    auto_cleanup: "自动删除临时目录中的旧文件",
    delete_older_than: "删除早于",
    delete_older_than_after: "的文件",
    days: " 天",
    clean_now: "立即清理",
    clean_now_hint: "按当前设置清理一次，不影响正在使用的文件",
    cleanup_scope: "仅清理本应用下载到临时目录的文件；下载目录不受影响。",
    download_dir: "下载目录",
    download_dir_hint: "右键「下载」时另存为对话框的默认位置，跟随系统下载目录。",
    servers_section_hint: "单击卡片切换，右侧按钮可编辑或删除。",
    no_servers_yet: "还没有服务器。",
    writable: "可写",
    edit: "编辑",
    tagline: "把 dufs 服务器上的文件，当本地文件用。",
    config_file: "配置文件",
    config_dir_missing: "（无法定位配置目录）",

    add_server_title: "添加服务器",
    add_server_hint: "填写 dufs 服务器的地址与认证信息。",
    edit_server_title: "编辑服务器",
    edit_server_hint: "修改后会自动重新连接。",
    test_connection: "测试连接",
    new_folder_hint: "在当前目录下创建一个新文件夹。",
    create: "创建",
    folder_name: "文件夹名称",
    move_rename_title: "移动 / 重命名",
    move_title: "移动",
    move_one_hint: "输入新名称，或 / 开头的完整路径。",
    move_many_hint: "输入目标文件夹，选中项将移动进去。",
    move_one_placeholder: "新名称或 /绝对/路径",
    move_many_placeholder: "目标文件夹或 /绝对/路径",
    overwrite_existing: "目标已存在时覆盖",
    confirm_delete_title: "确认删除",
    confirm_delete_hint: "服务器端删除不可恢复。",
    exists_title: "目标已存在",
    exists_hint: "覆盖后原有内容会被替换。",
    remote_exists_title: "远端已存在同名文件",
    remote_exists_hint: "覆盖后原有文件会被替换。",
    name: "名称",
    name_placeholder: "留空则使用地址，例如 192.168.1.20:5000",
    name_hint: "别名，仅显示用；留空时自动使用服务器地址",
    address: "地址",
    path_prefix: "路径前缀",
    path_prefix_hint: "对应 dufs 的 --path-prefix，只填 files 这样的值，不要带斜杠",
    username: "用户名",
    password: "密码",
    skip_tls: "跳过 HTTPS 证书校验（自签证书）",
    use_proxy: "使用系统代理（局域网通常关闭）",
    backup_dirs_label: "备份目录",
    backup_dirs_placeholder: "/photos
/folder1",
    backup_dirs_hint: "每行一个目录。在这些目录下上传并遇到同名文件时，先把原文件复制到 /backup/<原路径>。",
    protected_path: "备份文件为只读：/backup 下的移动与删除已禁用",
    test_root_missing: "服务器可达，但根目录不存在",
    test_failed_prefix: "连接失败：{0}",
    testing_connection: "正在测试连接…",

    err_not_connected: "未连接",
    err_cancelled: "已取消",
    err_unauthorized: "未登录或用户名/密码错误",
    err_forbidden: "没有权限：服务器该目录为只读",
    err_not_found: "路径不存在",
    err_bad_prefix: "服务器地址或路径前缀无效（HTTP 400）",
    err_status: "服务器返回 {0}：{1}",
    err_network: "网络错误：{0}",
    err_io: "读写本地文件失败：{0}",
    err_parse: "服务器响应无法解析：{0}",
    shell_open_failed: "ShellExecute 返回 {rc}（可能没有关联的打开方式）",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrips() {
        for lang in [Lang::En, Lang::Zh] {
            assert_eq!(Lang::from_config(lang.as_config()), lang);
        }
        assert_eq!(Lang::from_config("nonsense"), Lang::En);
    }

    #[test]
    fn default_is_english() {
        assert_eq!(Lang::default(), Lang::En);
    }

    #[test]
    fn every_string_is_present_in_both_languages() {
        // Nothing to compare at runtime with fields, but the templated
        // messages must produce text in both languages. This exercises each
        // method once so a `match` arm that silently returned "" would be
        // noticeable.
        for lang in [Lang::En, Lang::Zh] {
            set_lang(lang);
            let s = t();
            assert!(!s.user("u").is_empty());
            assert!(!s.items(1).is_empty());
            assert!(!s.selected(1).is_empty());
            assert!(!s.connect_failed("e").is_empty());
            assert!(!s.failed("e").is_empty());
            assert!(!s.saved_to("p").is_empty());
            assert!(!s.moved(1).is_empty());
            assert!(!s.queued_downloads(1).is_empty());
            assert!(!s.queued_uploads(1).is_empty());
            assert!(!s.no_files_in_folder("f").is_empty());
            assert!(!s.download_n(2).is_empty());
            assert!(!s.cleanup_done(1, "1 KB").is_empty());
            assert!(!s.cleanup_failed(1).is_empty());
            assert!(!s.temp_dir_placeholder("d").is_empty());
            assert!(!s.currently_using("p").is_empty());
            assert!(!s.version("1").is_empty());
            assert!(!s.current_dir("p").is_empty());
            assert!(!s.will_delete(1).is_empty());
            assert!(!s.n_exist(1).is_empty());
            assert!(!s.remember_password().is_empty());
            assert!(!s.connect_ok(true, false, true).is_empty());
            assert!(!s.test_failed("e").is_empty());
            assert!(!s.type_label_suffix("pdf").is_empty());
            assert!(!s.upload_done("a").is_empty());
            assert!(!s.upload_done_backed_up("a", "/backup/a").is_empty());
        }
        set_lang(Lang::En);
    }

    #[test]
    fn switching_language_changes_text() {
        set_lang(Lang::En);
        let en = t().settings;
        set_lang(Lang::Zh);
        let zh = t().settings;
        assert_ne!(en, zh);
        set_lang(Lang::En);
    }
}
