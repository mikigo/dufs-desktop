//! Background worker.
//!
//! The UI thread never touches the network. It sends `Cmd`s and drains `Ev`s
//! once per frame.
//!
//! Shape: one dedicated OS thread owns the command loop and calls
//! `block_on` for each command. Transfers are `spawn`ed onto the shared tokio
//! runtime with a semaphore, so a big upload queue cannot block listing a
//! directory. Blocking `recv` never runs on a tokio worker thread, which is
//! what keeps the runtime healthy.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crossbeam_channel::{Receiver, Sender};
use tokio::sync::Semaphore;

use crate::api::{ApiError, Client, Credentials, Listing, Progress};
use crate::config::ServerConfig;
use crate::remote_path::RemotePath;

/// Request id, used to drop responses superseded by a newer navigation.
pub type ReqId = u64;
pub type TransferId = u64;

#[derive(Debug)]
pub enum Cmd {
    Connect {
        server: usize,
        config: ServerConfig,
        credentials: Option<Credentials>,
    },
    Disconnect {
        server: usize,
    },
    /// Probe a server without touching the connected client pool.
    ///
    /// The settings dialog's "test connection" button sends this instead of
    /// blocking the UI thread on a request: the answer arrives as
    /// [`Ev::TestResult`] like every other network result.
    TestConnection {
        config: ServerConfig,
        credentials: Option<Credentials>,
    },
    List {
        server: usize,
        req: ReqId,
        path: RemotePath,
    },
    /// Listing used only to populate a folder-tree node.
    TreeList {
        server: usize,
        path: RemotePath,
    },
    Search {
        server: usize,
        req: ReqId,
        path: RemotePath,
        query: String,
    },
    MkCol {
        server: usize,
        path: RemotePath,
    },
    Delete {
        server: usize,
        paths: Vec<RemotePath>,
    },
    /// Move several paths, each to its own full target. Covers both "rename"
    /// (one pair) and "move into folder" (many pairs), and creates any missing
    /// destination folders first.
    MoveTo {
        server: usize,
        pairs: Vec<(RemotePath, RemotePath)>,
        overwrite: bool,
    },
    Upload {
        server: usize,
        id: TransferId,
        local: PathBuf,
        remote: RemotePath,
        /// Directory path segments (relative to `remote`'s parent) that must
        /// exist before the PUT; empty for a plain file upload.
        mkdirs: Vec<RemotePath>,
        /// When false, a target that already exists is reported back instead
        /// of overwritten (dufs's PUT replaces silently).
        overwrite: bool,
        /// Server-side backup folders from the server's config. When the
        /// target exists and lies under one of these, the old file is copied
        /// to `/backup/<original path>` before it is replaced.
        backup_dirs: Vec<String>,
    },
    Download {
        server: usize,
        id: TransferId,
        remote: RemotePath,
        target: PathBuf,
        is_dir: bool,
    },
    Cancel {
        id: TransferId,
    },
    Shutdown,
}

/// What to do about an existing upload target.
///
/// `None` means "no backup configured for this path", which makes the caller
/// fall back to the usual overwrite prompt. A backup sends the old file to
/// `/backup/<original path>-<timestamp>`.
fn backup_decision(backup_dirs: &[String], remote: &RemotePath) -> Option<RemotePath> {
    if !crate::config::backup_applies_to(backup_dirs, remote) {
        return None;
    }
    crate::config::backup_target(remote, &crate::config::timestamp_suffix())
}

pub enum Ev {
    /// Result of [`Cmd::TestConnection`].
    TestResult {
        result: Result<Listing, ApiError>,
    },
    Connected {
        server: usize,
        result: Result<ConnectedInfo, ApiError>,
    },
    Listed {
        server: usize,
        req: ReqId,
        result: Result<DirResult, ApiError>,
    },
    /// A listing fetched purely to fill in one tree node. Separate from
    /// `Listed` so a tree expansion can never be mistaken for a table result.
    TreeLoaded {
        server: usize,
        result: Result<DirResult, ApiError>,
    },
    Searched {
        server: usize,
        req: ReqId,
        result: Result<(RemotePath, Listing), ApiError>,
    },
    Mutated {
        server: usize,
        /// Directories whose cached listing is now stale.
        parents: Vec<RemotePath>,
        result: Result<(), ApiError>,
    },
    TransferProgress {
        server: usize,
        id: TransferId,
        done: u64,
        total: Option<u64>,
    },
    TransferDone {
        server: usize,
        id: TransferId,
        result: Result<(), ApiError>,
    },
    /// An upload target already exists and the user has not confirmed
    /// overwriting it. The UI shows a prompt and re-sends with `overwrite`.
    /// The overwritten file was copied to `backup` before being replaced.
    UploadBackedUp {
        server: usize,
        id: TransferId,
        backup: RemotePath,
    },
    UploadConflict {
        server: usize,
        id: TransferId,
        local: PathBuf,
        remote: RemotePath,
    },
    /// A move found destinations already taken; the UI asks before overwriting.
    MoveConflict {
        server: usize,
        /// The full move, so confirming can re-send it with `overwrite`.
        pairs: Vec<(RemotePath, RemotePath)>,
        taken: Vec<String>,
    },
    /// A move/rename finished; `failed` is (name, message) per item.
    MoveDone {
        server: usize,
        moved: usize,
        failed: Vec<(String, String)>,
    },
}

#[derive(Debug, Clone)]
pub struct ConnectedInfo {
    pub user: Option<String>,
    pub allow_upload: bool,
    pub allow_delete: bool,
    pub allow_search: bool,
    pub allow_archive: bool,
    /// True when the server requires authentication (dufs's `auth` field),
    /// whether or not it was satisfied. Shown in the settings dialog so a
    /// silently anonymous connection is visible.
    pub auth_required: bool,
}

#[derive(Debug, Clone)]
pub struct DirResult {
    pub path: RemotePath,
    pub listing: Listing,
}

/// Handle the UI keeps. Dropping it stops the worker.
pub struct Worker {
    tx: Sender<Cmd>,
    rx: Receiver<Ev>,
    _runtime: tokio::runtime::Runtime,
    _thread: std::thread::JoinHandle<()>,
}

impl Worker {
    pub fn spawn() -> Self {
        let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded::<Cmd>();
        let (ev_tx, ev_rx) = crossbeam_channel::unbounded::<Ev>();

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("dufs-io")
            .build()
            .expect("tokio runtime");

        let rt = runtime.handle().clone();
        let clients: ClientMap = Arc::default();
        let transfers = Arc::new(Semaphore::new(3));
        let cancels: Arc<Mutex<HashMap<TransferId, Arc<AtomicBool>>>> = Arc::default();

        let thread = std::thread::Builder::new()
            .name("dufs-dispatch".into())
            .spawn(move || {
                dispatch_loop(rt, cmd_rx, ev_tx, clients, transfers, cancels)
            })
            .expect("dispatch thread");

        Self {
            tx: cmd_tx,
            rx: ev_rx,
            _runtime: runtime,
            _thread: thread,
        }
    }

    pub fn send(&self, cmd: Cmd) {
        // A closed channel means the dispatcher died; the UI keeps running
        // and reports failures through the normal error path.
        let _ = self.tx.send(cmd);
    }

    /// Non-blocking drain of everything produced since the last frame.
    pub fn drain(&self) -> Vec<Ev> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

type ClientMap = Arc<Mutex<HashMap<usize, Arc<Client>>>>;
type CancelMap = Arc<Mutex<HashMap<TransferId, Arc<AtomicBool>>>>;

fn dispatch_loop(
    rt: tokio::runtime::Handle,
    cmd_rx: Receiver<Cmd>,
    ev_tx: Sender<Ev>,
    clients: ClientMap,
    transfers: Arc<Semaphore>,
    cancels: CancelMap,
) {
    // Blocking receive on a plain thread: tokio workers stay free.
    while let Ok(cmd) = cmd_rx.recv() {
        let ev_tx = ev_tx.clone();
        let clients = clients.clone();
        let cancels = cancels.clone();
        let transfers = transfers.clone();
        match cmd {
            Cmd::Shutdown => return,
            Cmd::Upload {
                server,
                id,
                local,
                remote,
                mkdirs,
                overwrite,
                backup_dirs,
            } => {
                let cancel = Arc::new(AtomicBool::new(false));
                cancels.lock().unwrap().insert(id, cancel.clone());
                rt.spawn(async move {
                    // dufs overwrites an existing file on PUT without a word,
                    // so check first unless the caller already confirmed.
                    if !overwrite
                        && let Some(client) = get_client(&clients, server)
                        && matches!(client.exists(&remote, false).await, Ok(true))
                    {
                        let backup = backup_decision(&backup_dirs, &remote);
                        if let Some(backup_to) = backup {
                            // Backing up is a precondition for overwriting:
                            // if the copy fails, abort rather than destroy
                            // the only copy of the old file.
                            match client.copy_path(&remote, &backup_to).await {
                                Ok(()) => {
                                    let _ = ev_tx.send(Ev::UploadBackedUp {
                                        server,
                                        id,
                                        backup: backup_to,
                                    });
                                }
                                Err(e) => {
                                    cancels.lock().unwrap().remove(&id);
                                    let _ = ev_tx.send(Ev::TransferDone {
                                        server,
                                        id,
                                        result: Err(ApiError::BackupFailed(
                                            backup_to.to_string(),
                                            e.to_string(),
                                        )),
                                    });
                                    return;
                                }
                            }
                        } else {
                            cancels.lock().unwrap().remove(&id);
                            let _ = ev_tx.send(Ev::UploadConflict {
                                server,
                                id,
                                local,
                                remote,
                            });
                            return;
                        }
                    }
                    run_transfer(
                        clients,
                        transfers,
                        server,
                        id,
                        ev_tx,
                        cancel,
                        cancels,
                        |client, progress| async move {
                            // PUT creates missing parents on dufs, but a
                            // folder upload that lands several levels deep
                            // should still work if that ever changes; the
                            // explicit MKCOLs are cheap and idempotent.
                            for dir in &mkdirs {
                                client.ensure_dir(dir).await?;
                            }
                            client.upload(&local, &remote, Some(progress)).await
                        },
                    )
                    .await;
                });
            }
            Cmd::Download {
                server,
                id,
                remote,
                target,
                is_dir,
            } => {
                let cancel = Arc::new(AtomicBool::new(false));
                cancels.lock().unwrap().insert(id, cancel.clone());
                rt.spawn(async move {
                    run_transfer(
                        clients,
                        transfers,
                        server,
                        id,
                        ev_tx,
                        cancel,
                        cancels,
                        |client, progress| async move {
                            if is_dir {
                                client.download_dir_zip(&remote, &target, Some(progress)).await
                            } else {
                                client.download(&remote, &target, Some(progress)).await
                            }
                        },
                    )
                    .await;
                });
            }
            Cmd::Cancel { id } => {
                if let Some(flag) = cancels.lock().unwrap().get(&id) {
                    flag.store(true, Ordering::Relaxed);
                }
            }
            Cmd::TestConnection {
                config,
                credentials,
            } => {
                // Spawned rather than run inline: a server that is slow to
                // answer must not delay the listing and search commands this
                // thread also dispatches.
                let ev_tx = ev_tx.clone();
                rt.spawn(async move {
                    let result = probe(config, credentials).await;
                    let _ = ev_tx.send(Ev::TestResult { result });
                });
            }
            simple => rt.block_on(handle_simple(simple, ev_tx, clients)),
        }
    }
}

/// One-off connectivity probe for the settings dialog.
async fn probe(
    config: ServerConfig,
    credentials: Option<Credentials>,
) -> Result<Listing, ApiError> {
    let client = Client::new(
        config.api_base(),
        credentials,
        config.use_proxy,
        config.skip_tls_verify,
    )?;
    client.list(&RemotePath::root()).await
}

/// Common transfer plumbing: permit, progress callback, cancel bookkeeping.
#[allow(clippy::too_many_arguments)]
async fn run_transfer<F, Fut>(
    clients: ClientMap,
    transfers: Arc<Semaphore>,
    server: usize,
    id: TransferId,
    ev_tx: Sender<Ev>,
    cancel: Arc<AtomicBool>,
    cancels: CancelMap,
    run: F,
) where
    F: FnOnce(Arc<Client>, Progress) -> Fut,
    Fut: std::future::Future<Output = Result<(), ApiError>>,
{
    let done = |result| {
        cancels.lock().unwrap().remove(&id);
        let _ = ev_tx.send(Ev::TransferDone { server, id, result });
    };
    let Some(client) = get_client(&clients, server) else {
        done(Err(ApiError::Network(crate::i18n::t().err_not_connected.into())));
        return;
    };
    // Limit concurrent transfers so a 200-file drop does not open 200 sockets.
    let Ok(_permit) = transfers.acquire_owned().await else {
        done(Err(ApiError::Cancelled));
        return;
    };
    let progress: Progress = {
        let ev_tx = ev_tx.clone();
        Arc::new(move |done, total| {
            let _ = ev_tx.send(Ev::TransferProgress {
                server,
                id,
                done,
                total,
            });
        })
    };
    let result = if cancel.load(Ordering::Relaxed) {
        Err(ApiError::Cancelled)
    } else {
        run(client, progress).await
    };
    done(result);
}

/// Commands that finish quickly and must stay ordered relative to each other.
async fn handle_simple(cmd: Cmd, ev_tx: Sender<Ev>, clients: ClientMap) {
    match cmd {
        Cmd::Connect {
            server,
            config,
            credentials,
        } => {
            let base = config.api_base();
            let result = match Client::new(
                base,
                credentials,
                config.use_proxy,
                config.skip_tls_verify,
            ) {
                Ok(client) => {
                    let client = Arc::new(client);
                    let probe = client.list(&RemotePath::root()).await;
                    match probe {
                        Ok(listing) => {
                            // Ask who we are before handing the client over,
                            // since the map owns it after insert.
                            let user = client
                                .check_auth()
                                .await
                                .ok()
                                .flatten()
                                .or(listing.user.clone());
                            clients.lock().unwrap().insert(server, client);
                            Ok(ConnectedInfo {
                                user,
                                allow_upload: listing.allow_upload,
                                allow_delete: listing.allow_delete,
                                allow_search: listing.allow_search,
                                allow_archive: listing.allow_archive,
                                auth_required: listing.auth,
                            })
                        }
                        Err(e) => Err(e),
                    }
                }
                Err(e) => Err(e),
            };
            let _ = ev_tx.send(Ev::Connected { server, result });
        }
        Cmd::Disconnect { server } => {
            clients.lock().unwrap().remove(&server);
        }
        Cmd::List { server, req, path } => {
            let result = fetch(&clients, server, &path).await;
            let _ = ev_tx.send(Ev::Listed {
                server,
                req,
                result,
            });
        }
        Cmd::TreeList { server, path } => {
            let result = fetch(&clients, server, &path).await;
            let _ = ev_tx.send(Ev::TreeLoaded { server, result });
        }
        Cmd::Search {
            server,
            req,
            path,
            query,
        } => {
            let result = match get_client(&clients, server) {
                Some(client) => client.search(&path, &query).await.map(|l| (path, l)),
                None => Err(ApiError::Network(crate::i18n::t().err_not_connected.into())),
            };
            let _ = ev_tx.send(Ev::Searched {
                server,
                req,
                result,
            });
        }
        Cmd::MkCol { server, path } => {
            let parent = path.parent().unwrap_or_else(RemotePath::root);
            let result = match get_client(&clients, server) {
                Some(client) => client.create_dir(&path).await,
                None => Err(ApiError::Network(crate::i18n::t().err_not_connected.into())),
            };
            let _ = ev_tx.send(Ev::Mutated {
                server,
                parents: vec![parent],
                result,
            });
        }
        Cmd::Delete { server, paths } => {
            // Defence in depth: the UI hides delete under /backup, but the
            // backups are the only copy of overwritten files, so the command
            // itself refuses them too.
            let paths: Vec<RemotePath> = paths
                .into_iter()
                .filter(|p| !crate::config::is_protected(p))
                .collect();
            let mut parents: Vec<RemotePath> =
                paths.iter().filter_map(|p| p.parent()).collect();
            parents.sort();
            parents.dedup();
            let result = match get_client(&clients, server) {
                Some(client) => {
                    let mut result = Ok(());
                    for path in &paths {
                        if let Err(e) = client.delete(path).await {
                            result = Err(e);
                            break;
                        }
                    }
                    result
                }
                None => Err(ApiError::Network(crate::i18n::t().err_not_connected.into())),
            };
            let _ = ev_tx.send(Ev::Mutated {
                server,
                parents,
                result,
            });
        }
        Cmd::MoveTo {
            server,
            pairs,
            overwrite,
        } => {
            let Some(client) = get_client(&clients, server) else {
                let _ = ev_tx.send(Ev::MoveDone {
                    server,
                    moved: 0,
                    failed: vec![(String::new(), crate::i18n::t().err_not_connected.into())],
                });
                return;
            };

            // Report taken destinations before anything is overwritten:
            // dufs's MOVE replaces silently. A destination that is an existing
            // *directory* is not a collision (moving into a folder is normal);
            // only an existing file at the target path is.
            //
            // Every collision is collected before returning: the confirmation
            // dialog lists them, and reporting only the first would understate
            // a batch move.
            if !overwrite {
                let mut taken: Vec<String> = Vec::new();
                for (from, to) in &pairs {
                    if from == to {
                        continue;
                    }
                    if matches!(client.exists(to, false).await, Ok(true)) {
                        taken.push(to.name().unwrap_or_default().to_owned());
                    }
                }
                if !taken.is_empty() {
                    let _ = ev_tx.send(Ev::MoveConflict {
                        server,
                        pairs: pairs.clone(),
                        taken,
                    });
                    return;
                }
            }

            let mut moved = 0usize;
            let mut failed: Vec<(String, String)> = Vec::new();
            for (from, to) in &pairs {
                if from == to {
                    continue;
                }
                // Same guard as delete: anything under /backup stays put.
                if crate::config::is_protected(from)
                    || crate::config::is_protected(to)
                {
                    failed.push((
                        to.name().unwrap_or_default().to_owned(),
                        crate::i18n::t().protected_path.into(),
                    ));
                    continue;
                }
                match client.move_into(from, to).await {
                    Ok(()) => moved += 1,
                    Err(e) => failed.push((
                        to.name().unwrap_or_default().to_owned(),
                        e.to_string(),
                    )),
                }
            }

            // Both ends changed: the destination gained entries, the source
            // folders lost them.
            let mut parents: Vec<RemotePath> = Vec::new();
            for (from, to) in &pairs {
                parents.extend(from.parent());
                parents.extend(to.parent());
            }
            parents.sort();
            parents.dedup();
            let _ = ev_tx.send(Ev::Mutated {
                server,
                parents,
                result: Ok(()),
            });
            let _ = ev_tx.send(Ev::MoveDone {
                server,
                moved,
                failed,
            });
        }
        Cmd::Upload { .. }
        | Cmd::Download { .. }
        | Cmd::Cancel { .. }
        | Cmd::TestConnection { .. }
        | Cmd::Shutdown => {}
    }
}

async fn fetch(clients: &ClientMap, server: usize, path: &RemotePath) -> Result<DirResult, ApiError> {
    match get_client(clients, server) {
        Some(client) => client
            .list(path)
            .await
            .map(|listing| DirResult {
                path: path.clone(),
                listing,
            }),
        None => Err(ApiError::Network(crate::i18n::t().err_not_connected.into())),
    }
}

fn get_client(clients: &ClientMap, server: usize) -> Option<Arc<Client>> {
    clients.lock().unwrap().get(&server).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_paths_are_dropped_before_delete() {
        // Mirrors the filter in `Cmd::Delete`: the UI hides these already,
        // but the command must refuse them on its own.
        let paths = vec![
            RemotePath::parse("/photos/a.txt"),
            RemotePath::parse("/backup/photos/a-1.txt"),
            RemotePath::parse("/backup"),
            RemotePath::parse("/docs/b.txt"),
        ];
        let kept: Vec<String> = paths
            .into_iter()
            .filter(|p| !crate::config::is_protected(p))
            .map(|p| p.to_string())
            .collect();
        assert_eq!(kept, vec!["/photos/a.txt", "/docs/b.txt"]);
    }

    #[test]
    fn backup_decision_only_fires_under_configured_dirs() {
        let dirs = vec!["/photos".to_owned()];
        let inside = RemotePath::parse("/photos/a.txt");
        let outside = RemotePath::parse("/docs/a.txt");

        let backup = backup_decision(&dirs, &inside).expect("inside is covered");
        let name = backup.name().unwrap_or_default();
        assert!(
            name.starts_with("a-") && name.ends_with(".txt"),
            "backup name should carry a stamp: {name}"
        );
        assert!(
            backup.to_string().starts_with("/backup/photos/"),
            "backup should live under /backup: {backup}"
        );

        assert!(backup_decision(&dirs, &outside).is_none());
        assert!(backup_decision(&[], &inside).is_none());
    }
}
