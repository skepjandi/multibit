//! BitTorrent downloads on top of `librqbit` (pure Rust, rustls, no system libraries).
//!
//! One lazily created `Session` serves every torrent. The session keeps no state of its own:
//! the manager's records hold the `.torrent` copy and the output folder, and a torrent that was
//! running when the daemon stopped is simply added again (existing data is re-verified, not
//! re-downloaded).

use crate::error::{Error, Result};
use crate::filename;
use crate::manager::{Inner, Live, Outcome, Stop};
use crate::model::{FileEntry, Kind, Record, State};
use librqbit::dht::DhtPersistenceConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ListenerOptions,
    ManagedTorrent, Session, SessionOptions, TorrentStatsState,
};
use std::collections::HashMap;
use std::net::{Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A `.torrent` file larger than this is not a torrent.
const MAX_METAINFO_BYTES: u64 = 32 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(500);
/// How long a magnet may wait for its explicit peers when nothing else can find any.
const PEERS_ONLY_RESOLVE_TIMEOUT: Duration = Duration::from_secs(10);

/// What a `.torrent` says about itself, in record terms.
pub(crate) struct Info {
    /// On-disk name: the file name for single-file torrents, the folder name otherwise.
    pub name: String,
    pub multi_file: bool,
    pub total: u64,
    pub files: Vec<FileEntry>,
    pub info_hash: String,
}

pub(crate) fn parse(bytes: &[u8]) -> Result<Info> {
    let meta = librqbit::torrent_from_bytes(bytes).map_err(invalid)?;
    let info = &meta.info.data;
    let multi_file = info.length.is_none();
    let raw_name = info
        .name
        .as_ref()
        .map(|n| String::from_utf8_lossy(n.as_ref()).into_owned())
        .filter(|n| !n.is_empty());
    let info_hash = meta.info_hash.as_string();
    let name = match raw_name {
        // librqbit writes a single file under its raw name (it rejects separators and `..`).
        Some(n) if !multi_file => n,
        Some(n) => filename::sanitize_filename(&n),
        None => format!("torrent-{info_hash}"),
    };
    let mut files = Vec::new();
    let mut total = 0u64;
    let validated = info.clone().validate().map_err(invalid)?;
    for details in validated.iter_file_details() {
        let path = details.filename.to_vec().join("/");
        total = total.saturating_add(details.len);
        files.push(FileEntry {
            path,
            size: details.len,
        });
    }
    if !multi_file {
        // The single entry's path is the file name itself.
        if let Some(first) = files.first_mut() {
            first.path.clone_from(&name);
        }
    }
    Ok(Info {
        name,
        multi_file,
        total,
        files,
        info_hash,
    })
}

pub(crate) fn read_torrent_file(path: &Path) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(Error::InvalidRequest(format!(
            "{} is not a file",
            path.display()
        )));
    }
    if meta.len() > MAX_METAINFO_BYTES {
        return Err(Error::InvalidRequest(
            "the .torrent file is too large".into(),
        ));
    }
    Ok(std::fs::read(path)?)
}

/// Delete the files a torrent record describes (best effort), then prune emptied folders.
fn delete_files(record: &Record) {
    let Some(files) = &record.files else { return };
    let root = record.dir.join(&record.filename);
    let multi = !(files.len() == 1 && files[0].path == record.filename);
    for file in files {
        let path = if multi {
            root.join(&file.path)
        } else {
            root.clone()
        };
        if let Err(e) = std::fs::remove_file(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!(
                    "multibit-downloads: cannot delete {}: {e}",
                    path.display()
                );
            }
        }
        if multi {
            let mut parent = path.parent().map(Path::to_path_buf);
            while let Some(dir) = parent {
                if dir.starts_with(&root) && std::fs::remove_dir(&dir).is_ok() {
                    parent = dir.parent().map(Path::to_path_buf);
                } else {
                    break;
                }
            }
        }
    }
}

pub(crate) struct Engine {
    session: tokio::sync::OnceCell<Arc<Session>>,
    handles: Mutex<HashMap<String, Arc<ManagedTorrent>>>,
}

impl Engine {
    pub fn new() -> Self {
        Self {
            session: tokio::sync::OnceCell::new(),
            handles: Mutex::new(HashMap::new()),
        }
    }

    fn handles(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<ManagedTorrent>>> {
        self.handles.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn session(&self, inner: &Inner) -> Result<Arc<Session>> {
        let session = self
            .session
            .get_or_try_init(|| async {
                std::fs::create_dir_all(&inner.cfg.default_dir)?;
                let mut last = None;
                // librqbit 9 takes one listen address, not a range: take the first free port.
                for port in inner.cfg.torrent.listen_ports.clone() {
                    let options = SessionOptions {
                        dht: inner.cfg.torrent.enable_dht.then(|| DhtSessionConfig {
                            persistence: Some(DhtPersistenceConfig {
                                config_filename: Some(inner.dht_file()),
                                ..Default::default()
                            }),
                            ..Default::default()
                        }),
                        listen: Some(ListenerOptions {
                            listen_addr: (Ipv6Addr::UNSPECIFIED, port).into(),
                            enable_upnp_port_forwarding: false,
                            ..Default::default()
                        }),
                        ratelimits: librqbit::limits::LimitsConfig {
                            download_bps: bps(inner.limiter.rate()),
                            upload_bps: None,
                        },
                        ..Default::default()
                    };
                    match Session::new_with_opts(inner.cfg.default_dir.clone(), options).await {
                        Ok(session) => return Ok(session),
                        Err(e) => last = Some(e),
                    }
                }
                Err(Error::Torrent(match last {
                    Some(e) => format!("cannot start the torrent session: {e:#}"),
                    None => "cannot start the torrent session: no listen ports configured".into(),
                }))
            })
            .await?;
        Ok(session.clone())
    }

    pub fn set_limit(&self, limit: Option<u64>) {
        if let Some(session) = self.session.get() {
            session.ratelimits.set_download_bps(bps(limit));
        }
    }

    /// Stop and forget an idle torrent's session state, deleting data if asked. Fire and forget.
    pub fn release(&self, inner: &Arc<Inner>, record: &Record, delete: bool) {
        let (inner, record) = (inner.clone(), record.clone());
        let rt = inner.rt.clone();
        rt.spawn(async move {
            let handle = inner.torrents.handles().remove(&record.id);
            match (handle, inner.torrents.session.get()) {
                (Some(handle), Some(session)) => {
                    if let Err(e) = session.delete(handle.id().into(), delete).await {
                        eprintln!("multibit-downloads: cannot release torrent: {e:#}");
                    }
                }
                _ if delete => delete_files(&record),
                _ => {}
            }
        });
    }

    pub async fn shutdown(&self) {
        if let Some(session) = self.session.get() {
            session.stop().await;
        }
    }
}

fn bps(limit: Option<u64>) -> Option<NonZeroU32> {
    limit.and_then(|v| NonZeroU32::new(u32::try_from(v).unwrap_or(u32::MAX)))
}

fn peers_of(record: &Record) -> Vec<SocketAddr> {
    record
        .torrent
        .iter()
        .flat_map(|t| t.peers.iter())
        .filter_map(|p| p.parse().ok())
        .collect()
}

async fn fetch_metainfo(inner: &Inner, record: &Record) -> Result<Vec<u8>> {
    let url = crate::http::parse_http_url(&record.url)?;
    let headers = crate::http::build_headers(&record.headers)?;
    let response = inner
        .client
        .get(url)
        .headers(headers)
        .send()
        .await
        .map_err(|e| Error::Torrent(format!("cannot fetch the .torrent file: {e}")))?;
    if !response.status().is_success() {
        return Err(Error::Torrent(format!(
            "cannot fetch the .torrent file: HTTP {}",
            response.status()
        )));
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_METAINFO_BYTES)
    {
        return Err(Error::Torrent("the .torrent file is too large".into()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| Error::Torrent(format!("cannot fetch the .torrent file: {e}")))?;
    if bytes.len() as u64 > MAX_METAINFO_BYTES {
        return Err(Error::Torrent("the .torrent file is too large".into()));
    }
    Ok(bytes.to_vec())
}

pub(crate) async fn run(
    inner: &Arc<Inner>,
    id: &str,
    live: &Arc<Live>,
    cancel: &CancellationToken,
) -> Outcome {
    match run_inner(inner, id, live, cancel).await {
        Ok(outcome) => outcome,
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

async fn run_inner(
    inner: &Arc<Inner>,
    id: &str,
    live: &Arc<Live>,
    cancel: &CancellationToken,
) -> Result<Outcome> {
    let record = inner
        .snapshot(id)
        .ok_or_else(|| Error::NotFound(id.to_string()))?;
    let session = inner.torrents.session(inner).await?;
    let existing = inner.torrents.handles().get(id).cloned();
    let handle = match existing {
        Some(handle) => {
            if handle.is_paused() {
                session
                    .unpause(&handle)
                    .await
                    .map_err(|e| Error::Torrent(format!("{e:#}")))?;
            }
            handle
        }
        None => {
            let Some(handle) = add(inner, &session, &record, cancel).await? else {
                return Ok(Outcome::Cancelled);
            };
            inner
                .torrents
                .handles()
                .insert(id.to_string(), handle.clone());
            handle
        }
    };
    let mut interval = tokio::time::interval(POLL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut seeding = false;
    loop {
        tokio::select! {
            () = cancel.cancelled() => break,
            _ = interval.tick() => {}
        }
        let stats = handle.stats();
        live.torrent_bytes
            .store(stats.progress_bytes, std::sync::atomic::Ordering::Relaxed);
        let peers = stats
            .live
            .as_ref()
            .map_or(0, |l| l.snapshot.peer_stats.live);
        live.connections
            .store(peers, std::sync::atomic::Ordering::Relaxed);
        if matches!(stats.state, TorrentStatsState::Error) {
            return Err(Error::Torrent(
                stats.error.unwrap_or_else(|| "the torrent failed".into()),
            ));
        }
        if stats.finished && !seeding {
            seeding = true;
            inner.update(id, |r| {
                r.downloaded = stats.total_bytes;
                r.total = Some(stats.total_bytes);
            });
            inner.mark_seeding(id);
        }
    }
    // Stopped on request: act on why.
    match live.stop_reason() {
        Some(Stop::Cancel) => release_now(inner, &session, id, &handle, true).await,
        Some(Stop::Remove { delete_file }) => {
            let finished = inner
                .snapshot(id)
                .is_some_and(|r| r.state == State::Seeding || r.state == State::Completed);
            release_now(inner, &session, id, &handle, delete_file || !finished).await;
        }
        Some(Stop::Pause) | None => {
            if let Err(e) = session.pause(&handle).await {
                eprintln!("multibit-downloads: cannot pause torrent: {e:#}");
            }
        }
        Some(Stop::Shutdown) => {}
    }
    Ok(Outcome::Cancelled)
}

async fn release_now(
    inner: &Inner,
    session: &Arc<Session>,
    id: &str,
    handle: &Arc<ManagedTorrent>,
    delete: bool,
) {
    inner.torrents.handles().remove(id);
    if let Err(e) = session.delete(handle.id().into(), delete).await {
        eprintln!("multibit-downloads: cannot release torrent: {e:#}");
    }
}

/// Resolve metadata (file, URL or magnet), record it and start the torrent. `None` if cancelled.
async fn add(
    inner: &Arc<Inner>,
    session: &Arc<Session>,
    record: &Record,
    cancel: &CancellationToken,
) -> Result<Option<Arc<ManagedTorrent>>> {
    let peers = peers_of(record);
    let saved = record
        .torrent
        .as_ref()
        .and_then(|t| t.metainfo_file.clone());
    let bytes = match saved {
        Some(path) => read_torrent_file(&PathBuf::from(path))?,
        None => {
            let bytes = if record.url.to_ascii_lowercase().starts_with("magnet:") {
                // With DHT off and no tracker in the link only `peers` can answer. librqbit 9
                // waits for peers forever, so say so up front and bound the wait.
                let peers_only = !inner.cfg.torrent.enable_dht
                    && !record.url.to_ascii_lowercase().contains("tr=");
                if peers_only && peers.is_empty() {
                    return Err(Error::Torrent(
                        "no known way to resolve peers: DHT is off, the link has no tracker and no peers were given".into(),
                    ));
                }
                let resolve = session.add_torrent(
                    AddTorrent::from_url(record.url.clone()),
                    Some(AddTorrentOptions {
                        list_only: true,
                        initial_peers: (!peers.is_empty()).then(|| peers.clone()),
                        ..Default::default()
                    }),
                );
                let limit = if peers_only {
                    PEERS_ONLY_RESOLVE_TIMEOUT
                } else {
                    Duration::MAX
                };
                let response = tokio::select! {
                    () = cancel.cancelled() => return Ok(None),
                    r = tokio::time::timeout(limit, resolve) => match r {
                        Ok(r) => r.map_err(|e| Error::Torrent(format!("cannot resolve the magnet link: {e:#}")))?,
                        Err(_) => return Err(Error::Torrent(
                            "cannot resolve the magnet link: none of the given peers answered".into(),
                        )),
                    },
                };
                match response {
                    AddTorrentResponse::ListOnly(listed) => listed.torrent_bytes.to_vec(),
                    _ => {
                        return Err(Error::Torrent(
                            "unexpected response resolving the magnet link".into(),
                        ))
                    }
                }
            } else {
                tokio::select! {
                    () = cancel.cancelled() => return Ok(None),
                    r = fetch_metainfo(inner, record) => r?,
                }
            };
            let copy = inner.torrents_dir().join(format!("{}.torrent", record.id));
            std::fs::write(&copy, &bytes)?;
            let copy = copy.to_string_lossy().into_owned();
            inner.update(&record.id, |r| {
                if let Some(t) = r.torrent.as_mut() {
                    t.metainfo_file = Some(copy);
                }
            });
            bytes
        }
    };
    let info = parse(&bytes)?;
    inner.update(&record.id, |r| {
        r.filename.clone_from(&info.name);
        r.total = Some(info.total);
        r.files = Some(info.files.clone());
        if let Some(t) = r.torrent.as_mut() {
            t.info_hash = Some(info.info_hash.clone());
        }
    });
    let output = if info.multi_file {
        record.dir.join(&info.name)
    } else {
        record.dir.clone()
    };
    std::fs::create_dir_all(&output)?;
    let options = AddTorrentOptions {
        // Resuming over data from an earlier run: verify it, keep what matches.
        overwrite: true,
        output_folder: Some(output.to_string_lossy().into_owned()),
        initial_peers: (!peers.is_empty()).then_some(peers),
        ..Default::default()
    };
    let added = tokio::select! {
        () = cancel.cancelled() => return Ok(None),
        r = session.add_torrent(AddTorrent::from_bytes(bytes), Some(options)) =>
            r.map_err(|e| Error::Torrent(format!("cannot start the torrent: {e:#}")))?,
    };
    let handle = match added {
        AddTorrentResponse::Added(_, h) | AddTorrentResponse::AlreadyManaged(_, h) => h,
        AddTorrentResponse::ListOnly(_) => {
            return Err(Error::Torrent("unexpected list-only response".into()))
        }
    };
    debug_assert_eq!(record.kind, Kind::Torrent);
    Ok(Some(handle))
}

fn invalid(e: impl std::fmt::Display) -> Error {
    Error::Torrent(format!("not a valid .torrent file: {e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_is_not_a_torrent() {
        assert!(matches!(parse(b"hello"), Err(Error::Torrent(_))));
    }
}
