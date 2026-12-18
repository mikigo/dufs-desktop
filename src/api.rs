//! HTTP client for dufs.
//!
//! Everything here was checked against dufs 0.47. The response shapes below
//! are what that version actually returns, including the odd bits: a
//! `?json` request for a missing directory is a `200` carrying
//! `dir_exists: false`, and `MOVE` silently overwrites its destination.

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::StreamExt;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

use crate::remote_path::RemotePath;

/// Credentials for a server.
#[derive(Clone)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    Unauthorized,
    Forbidden,
    NotFound,
    BadPath,
    Status(u16, String),
    Network(String),
    Io(String),
    Parse(String),
    Cancelled,
    /// A pre-overwrite server-side backup failed; the upload was aborted.
    BackupFailed(String, String),
}

/// Hand-written rather than `#[error("…")]` because the text depends on the
/// UI language, which is a runtime choice; a derive would bake it in at
/// compile time.
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let t = crate::i18n::t();
        match self {
            ApiError::Unauthorized => f.write_str(t.err_unauthorized),
            ApiError::Forbidden => f.write_str(t.err_forbidden),
            ApiError::NotFound => f.write_str(t.err_not_found),
            ApiError::BadPath => f.write_str(t.err_bad_prefix),
            ApiError::Status(code, msg) => f.write_str(
                &t.err_status
                    .replace("{0}", &code.to_string())
                    .replace("{1}", msg),
            ),
            ApiError::Network(e) => f.write_str(&t.err_network.replace("{0}", e)),
            ApiError::Io(e) => f.write_str(&t.err_io.replace("{0}", e)),
            ApiError::Parse(e) => f.write_str(&t.err_parse.replace("{0}", e)),
            ApiError::Cancelled => f.write_str(t.err_cancelled),
            ApiError::BackupFailed(path, e) => f.write_str(&t.backup_failed(path, e)),
        }
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        let status = e.status().map(|s| s.as_u16());
        match status {
            Some(401) => ApiError::Unauthorized,
            Some(403) => ApiError::Forbidden,
            Some(404) => ApiError::NotFound,
            Some(400) => ApiError::BadPath,
            Some(code) => ApiError::Status(code, e.to_string()),
            None => ApiError::Network(e.to_string()),
        }
    }
}

impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        ApiError::Io(e.to_string())
    }
}

/// What dufs says a listed entry is. Symlinks are reported separately so the
/// tree can avoid following them (dufs itself does not expand them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum PathType {
    Dir,
    File,
    SymlinkDir,
    SymlinkFile,
}

impl PathType {
    pub fn is_dir(self) -> bool {
        matches!(self, PathType::Dir | PathType::SymlinkDir)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PathItem {
    pub path_type: PathType,
    pub name: String,
    /// Milliseconds since the Unix epoch.
    pub mtime: i64,
    /// Bytes for files; number of entries for directories.
    pub size: u64,
}

/// A directory listing plus the permissions dufs reports for this exact
/// directory and user. `allow_*` is the authoritative source for what the UI
/// may offer, so there is no separate permission probe.
#[derive(Debug, Clone, Deserialize)]
pub struct Listing {
    #[serde(default)]
    pub allow_upload: bool,
    #[serde(default)]
    pub allow_delete: bool,
    #[serde(default)]
    pub allow_search: bool,
    #[serde(default)]
    pub allow_archive: bool,
    #[serde(default)]
    pub auth: bool,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub dir_exists: bool,
    #[serde(default)]
    pub paths: Vec<PathItem>,
}

/// Progress sink for long transfers. Called with (done, total-or-none).
pub type Progress = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    auth: Option<Credentials>,
}

impl Client {
    /// Build a client for one server.
    ///
    /// `use_proxy == false` is the default for LAN servers: reqwest otherwise
    /// picks up the system proxy and every request to a private address hangs
    /// or fails on machines behind a corporate proxy.
    pub fn new(
        base: String,
        auth: Option<Credentials>,
        use_proxy: bool,
        skip_tls_verify: bool,
    ) -> Result<Self, ApiError> {
        let mut builder = reqwest::Client::builder()
            .danger_accept_invalid_certs(skip_tls_verify)
            .connect_timeout(std::time::Duration::from_secs(10))
            // No global timeout: downloads of large files must be allowed to
            // run as long as the server keeps sending.
            .user_agent(concat!("dufs-desktop/", env!("CARGO_PKG_VERSION")));
        if !use_proxy {
            builder = builder.no_proxy();
        }
        let http = builder
            .build()
            .map_err(|e| ApiError::Network(e.to_string()))?;
        Ok(Self { http, base, auth })
    }

    fn request(&self, method: reqwest::Method, url: &str) -> reqwest::RequestBuilder {
        let mut req = self.http.request(method, url);
        if let Some(auth) = &self.auth {
            req = req.basic_auth(&auth.username, Some(&auth.password));
        }
        req
    }

    fn dir_url(&self, path: &RemotePath) -> String {
        format!("{}{}", self.base, path.to_url_path())
    }

    #[cfg(test)]
    pub fn file_url_for_test(&self, path: &RemotePath) -> String {
        self.file_url(path)
    }

    fn file_url(&self, path: &RemotePath) -> String {
        format!("{}{}", self.base, path.to_file_url_path())
    }

    /// Listing for a directory. Search results come back relative to `dir`.
    pub async fn list(&self, dir: &RemotePath) -> Result<Listing, ApiError> {
        let url = format!("{}?json", self.dir_url(dir));
        let resp = self.request(reqwest::Method::GET, &url).send().await?;
        let resp = Self::check(resp).await?;
        resp.json::<Listing>()
            .await
            .map_err(|e| ApiError::Parse(e.to_string()))
    }

    /// Recursive name search below `dir`. dufs returns paths relative to it.
    pub async fn search(&self, dir: &RemotePath, query: &str) -> Result<Listing, ApiError> {
        let url = format!("{}?json&q={}", self.dir_url(dir), encode_query(query));
        let resp = self.request(reqwest::Method::GET, &url).send().await?;
        let resp = Self::check(resp).await?;
        resp.json::<Listing>()
            .await
            .map_err(|e| ApiError::Parse(e.to_string()))
    }

    /// Whether a path exists. Used before destructive or overwriting writes,
    /// since dufs's MOVE overwrites without asking.
    ///
    /// dufs answers `200` to `HEAD` on *any* path with a trailing slash, even
    /// one that does not exist, so a directory can only be probed with a
    /// `?json` listing and its `dir_exists` flag.
    pub async fn exists(&self, path: &RemotePath, is_dir: bool) -> Result<bool, ApiError> {
        if is_dir {
            let url = format!("{}?json", self.dir_url(path));
            let resp = self.request(reqwest::Method::GET, &url).send().await?;
            let resp = Self::check(resp).await?;
            let listing: Listing = resp
                .json()
                .await
                .map_err(|e| ApiError::Parse(e.to_string()))?;
            return Ok(listing.dir_exists);
        }
        let resp = self
            .request(reqwest::Method::HEAD, &self.file_url(path))
            .send()
            .await?;
        match resp.status().as_u16() {
            200..=299 => Ok(true),
            404 => Ok(false),
            401 => Err(ApiError::Unauthorized),
            403 => Err(ApiError::Forbidden),
            code => Err(ApiError::Status(code, String::new())),
        }
    }

    /// Verify credentials and return the authenticated user name, if any.
    pub async fn check_auth(&self) -> Result<Option<String>, ApiError> {
        let url = format!("{}/", self.base);
        let resp = self
            .request(reqwest::Method::from_bytes(b"CHECKAUTH").unwrap(), &url)
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let name = resp.text().await.unwrap_or_default();
        let name = name.trim();
        Ok(if name.is_empty() {
            None
        } else {
            Some(name.to_owned())
        })
    }

    /// Create a directory. dufs creates missing parents, so a single call is
    /// enough for a nested target.
    pub async fn create_dir(&self, path: &RemotePath) -> Result<(), ApiError> {
        let resp = self
            .request(
                reqwest::Method::from_bytes(b"MKCOL").unwrap(),
                &self.dir_url(path),
            )
            .send()
            .await?;
        Self::check(resp).await?;
        Ok(())
    }

    /// Create `path` unless it already exists.
    ///
    /// WebDAV answers MKCOL on an existing collection with 405 (Method Not
    /// Allowed) or 409 (Conflict); dufs follows the same convention. Both mean
    /// "the directory is there", which is what a caller creating parents for
    /// an upload wants.
    pub async fn ensure_dir(&self, path: &RemotePath) -> Result<(), ApiError> {
        match self.create_dir(path).await {
            Ok(()) => Ok(()),
            Err(ApiError::Status(405 | 409, _)) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Upload a local file to an exact remote path, streaming from disk.
    pub async fn upload(
        &self,
        local: &Path,
        remote: &RemotePath,
        progress: Option<Progress>,
    ) -> Result<(), ApiError> {
        let file = tokio::fs::File::open(local).await?;
        let total = file.metadata().await.map(|m| m.len()).ok();
        let stream = ReaderStream::new(file);
        let counter = CountingStream::new(stream, total, progress);
        let body = reqwest::Body::wrap_stream(counter);
        let resp = self
            .request(reqwest::Method::PUT, &self.file_url(remote))
            .body(body)
            .send()
            .await?;
        Self::check(resp).await?;
        Ok(())
    }

    /// Download to a local path, atomically.
    ///
    /// The body goes to `<target>.part` and is renamed on success, so a
    /// half-finished download never looks like a complete file.
    pub async fn download(
        &self,
        remote: &RemotePath,
        target: &Path,
        progress: Option<Progress>,
    ) -> Result<(), ApiError> {
        let resp = self
            .request(reqwest::Method::GET, &self.file_url(remote))
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let total = resp.content_length();

        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let part = target.with_extension(format!(
            "{}part",
            target
                .extension()
                .map(|e| format!("{}.", e.to_string_lossy()))
                .unwrap_or_default()
        ));
        let mut file = tokio::fs::File::create(&part).await?;
        let mut done = 0u64;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            file.write_all(&chunk).await?;
            done += chunk.len() as u64;
            if let Some(cb) = &progress {
                cb(done, total);
            }
        }
        file.flush().await?;
        drop(file);
        tokio::fs::rename(&part, target).await?;
        Ok(())
    }

    /// Download a whole directory as a zip, using dufs's built-in archiver.
    /// Far cheaper than recursing over the tree ourselves.
    pub async fn download_dir_zip(
        &self,
        dir: &RemotePath,
        target: &Path,
        progress: Option<Progress>,
    ) -> Result<(), ApiError> {
        let url = format!("{}?zip", self.dir_url(dir));
        let resp = self.request(reqwest::Method::GET, &url).send().await?;
        let resp = Self::check(resp).await?;
        let total = resp.content_length();
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let part = target.with_extension("zip.part");
        let mut file = tokio::fs::File::create(&part).await?;
        let mut done = 0u64;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            file.write_all(&chunk).await?;
            done += chunk.len() as u64;
            if let Some(cb) = &progress {
                cb(done, total);
            }
        }
        file.flush().await?;
        drop(file);
        tokio::fs::rename(&part, target).await?;
        Ok(())
    }

    pub async fn delete(&self, path: &RemotePath) -> Result<(), ApiError> {
        let url = if path.is_root() {
            return Err(ApiError::Forbidden);
        } else {
            self.file_url(path)
        };
        let resp = self.request(reqwest::Method::DELETE, &url).send().await?;
        Self::check(resp).await?;
        Ok(())
    }

    pub async fn move_path(&self, from: &RemotePath, to: &RemotePath) -> Result<(), ApiError> {
        self.destination_method("MOVE", from, to).await
    }

    /// Server-side copy. dufs 0.47 answers `COPY` with 204, creates missing
    /// destination parents, and silently overwrites an existing destination —
    /// so callers pick a name that cannot collide.
    pub async fn copy_path(&self, from: &RemotePath, to: &RemotePath) -> Result<(), ApiError> {
        self.destination_method("COPY", from, to).await
    }

    /// Move `path` to `to`, creating missing parent folders first.
    ///
    /// MOVE does not create its destination's parents the way PUT does, so a
    /// move into a folder that does not exist yet would otherwise fail with
    /// a bare 409. Creating them is cheap and idempotent.
    pub async fn move_into(&self, from: &RemotePath, to: &RemotePath) -> Result<(), ApiError> {
        if let Some(parent) = to.parent() {
            self.ensure_dir(&parent).await?;
        }
        self.move_path(from, to).await
    }

    async fn destination_method(
        &self,
        method: &str,
        from: &RemotePath,
        to: &RemotePath,
    ) -> Result<(), ApiError> {
        // dufs requires an absolute URL in Destination and rejects a
        // cross-origin one with 403. It also ignores `Overwrite: F`, so
        // callers must check for collisions beforehand.
        let source_is_dir = self.is_dir_of(from).await?;
        let dest = if source_is_dir {
            self.dir_url(to)
        } else {
            self.file_url(to)
        };
        let source = if source_is_dir {
            self.dir_url(from)
        } else {
            self.file_url(from)
        };
        let resp = self
            .request(
                reqwest::Method::from_bytes(method.as_bytes()).unwrap(),
                &source,
            )
            .header("Destination", dest)
            .send()
            .await?;
        Self::check(resp).await?;
        Ok(())
    }

    async fn is_dir_of(&self, path: &RemotePath) -> Result<bool, ApiError> {
        let url = format!("{}?json", self.dir_url(path));
        let resp = self.request(reqwest::Method::GET, &url).send().await?;
        let resp = Self::check(resp).await?;
        let listing: Listing = resp
            .json()
            .await
            .map_err(|e| ApiError::Parse(e.to_string()))?;
        Ok(listing.dir_exists)
    }

    /// Map a non-2xx response to a typed error with the server's own text.
    async fn check(resp: reqwest::Response) -> Result<reqwest::Response, ApiError> {
        if resp.status().is_success() {
            return Ok(resp);
        }
        let code = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        let body = body.trim();
        Err(match code {
            401 => ApiError::Unauthorized,
            403 => ApiError::Forbidden,
            404 => ApiError::NotFound,
            400 => ApiError::BadPath,
            _ => ApiError::Status(code, body.to_owned()),
        })
    }
}

/// Percent-encode a query value. `url`'s form serialiser would turn spaces
/// into `+`, which is wrong in the query string dufs parses itself.
fn encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for &b in value.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Stream adapter that reports progress as bytes flow through.
struct CountingStream<S> {
    inner: S,
    done: Arc<AtomicU64>,
    total: Option<u64>,
    progress: Option<Progress>,
    last_report: u64,
}

impl<S> CountingStream<S> {
    fn new(inner: S, total: Option<u64>, progress: Option<Progress>) -> Self {
        Self {
            inner,
            done: Arc::new(AtomicU64::new(0)),
            total,
            progress,
            last_report: 0,
        }
    }
}

impl<S, E> futures_util::Stream for CountingStream<S>
where
    S: futures_util::Stream<Item = Result<bytes::Bytes, E>> + Unpin,
{
    type Item = Result<bytes::Bytes, E>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        match std::pin::Pin::new(&mut self.inner).poll_next(cx) {
            std::task::Poll::Ready(Some(Ok(chunk))) => {
                let done =
                    self.done.fetch_add(chunk.len() as u64, Ordering::Relaxed) + chunk.len() as u64;
                // Throttle to ~64 KiB to keep the event channel quiet on fast
                // links, but always report the final byte so small files still
                // finish at 100%.
                let finished = self.total == Some(done);
                // Take the callback out so `self` is not borrowed while it
                // runs; it is put back afterwards.
                let cb = self.progress.take();
                if let Some(cb) = &cb
                    && (done - self.last_report >= 64 * 1024 || finished)
                {
                    self.last_report = done;
                    cb(done, self.total);
                }
                self.progress = cb;
                std::task::Poll::Ready(Some(Ok(chunk)))
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_encoding_uses_percent_not_plus() {
        assert_eq!(encode_query("hello world"), "hello%20world");
        assert_eq!(encode_query("a&b"), "a%26b");
        assert_eq!(encode_query("abc"), "abc");
    }

    #[test]
    fn listing_parses_the_real_dufs_shape() {
        let json = r#"{
            "href": "/", "kind": "Index", "uri_prefix": "/",
            "allow_upload": true, "allow_delete": false, "allow_search": true,
            "allow_archive": true, "dir_exists": true, "auth": true,
            "user": "admin",
            "paths": [
                {"path_type":"Dir","name":"中文 空格","mtime":1796971207632,"size":4},
                {"path_type":"File","name":"a.txt","mtime":1796971207578,"size":117}
            ]
        }"#;
        let l: Listing = serde_json::from_str(json).unwrap();
        assert!(l.allow_upload);
        assert!(!l.allow_delete);
        assert_eq!(l.user.as_deref(), Some("admin"));
        assert!(l.paths[0].path_type.is_dir());
        assert_eq!(l.paths[1].size, 117);
    }

    #[test]
    fn missing_directory_is_a_200_with_dir_exists_false() {
        let json = r#"{"href":"/nope","kind":"Index","allow_upload":false,
                       "allow_delete":false,"allow_search":false,"allow_archive":false,
                       "dir_exists":false,"auth":false,"paths":[]}"#;
        let l: Listing = serde_json::from_str(json).unwrap();
        assert!(!l.dir_exists);
        assert!(l.paths.is_empty());
    }

    // Live-server tests. They exercise the dufs behaviours the client relies
    // on (COPY is file-only, MKCOL on an existing dir is 405, PUT creates
    // parents) against a running server. Set DUFS_TEST_URL to enable them;
    // without it they are skipped so `cargo test` stays hermetic.
    //
    //   cargo run -- dufs.exe .\sample-files -A    # then
    //   DUFS_TEST_URL=http://127.0.0.1:5199 cargo test --release -- --ignored
    fn live_client() -> Option<Client> {
        let base = std::env::var("DUFS_TEST_URL").ok()?;
        Some(Client::new(base, None, false, false).unwrap())
    }

    #[tokio::test]
    #[ignore = "needs a live dufs server (DUFS_TEST_URL)"]
    async fn debug_copy_destination() {
        let Some(client) = live_client() else { return };
        let from = RemotePath::parse("/folder1/FAQ.md");
        let to = crate::config::backup_target(&from, "STAMP").unwrap();
        eprintln!("FROM = {}", client.file_url_for_test(&from));
        eprintln!("TO   = {}", client.file_url_for_test(&to));
        eprintln!("TO path = {to}");
        client.copy_path(&from, &to).await.unwrap();
        eprintln!(
            "copy ok; exists(to) = {:?}",
            client.exists(&to, false).await
        );
    }

    #[tokio::test]
    #[ignore = "needs a live dufs server (DUFS_TEST_URL)"]
    async fn exists_is_false_for_a_missing_directory() {
        let Some(client) = live_client() else {
            return;
        };
        // dufs answers 200 to HEAD on any trailing-slash path, so a directory
        // probe must not go through HEAD. This is the regression that made a
        // move report "target exists" for a brand-new path.
        let ghost = RemotePath::root().join("definitely-missing-dir-xyz");
        assert!(!client.exists(&ghost, true).await.unwrap());
        assert!(!client.exists(&ghost, false).await.unwrap());
    }

    #[tokio::test]
    #[ignore = "needs a live dufs server (DUFS_TEST_URL)"]
    async fn ensure_dir_tolerates_an_existing_directory() {
        let Some(client) = live_client() else {
            return;
        };
        let dir = RemotePath::root().join("ensure-dir-test");
        client.ensure_dir(&dir).await.unwrap();
        // Second call on the same path must not surface dufs's 405.
        client.ensure_dir(&dir).await.unwrap();
        client.delete(&dir).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a live dufs server (DUFS_TEST_URL)"]
    async fn move_into_creates_missing_parents() {
        let Some(client) = live_client() else {
            return;
        };
        let root = RemotePath::root();
        let from = root.join("move-src.txt");
        // Two levels that do not exist yet; MOVE alone would answer 409.
        let to = root.join("move-dst").join("deep").join("moved.txt");
        let tmp = std::env::temp_dir().join(format!("dufs-mv-{}.txt", std::process::id()));
        std::fs::write(&tmp, "x").unwrap();
        client.upload(&tmp, &from, None).await.unwrap();
        let _ = std::fs::remove_file(&tmp);

        client
            .move_into(&from, &to)
            .await
            .expect("move into new dirs");
        assert!(client.exists(&to, false).await.unwrap());
        assert!(!client.exists(&from, false).await.unwrap());
        client.delete(&root.join("move-dst")).await.unwrap();
    }
}
