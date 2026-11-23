//! Download queue: add / pause / resume / cancel / remove, `max_active` scheduling, progress and
//! speed tracking, and persistence. Transfers themselves live in [`crate::http`] and
//! [`crate::torrent`]; this module owns the state machine around them.
//!
//! Every running download is one task on the caller-supplied tokio runtime. State changes are made
//! synchronously under one mutex; a task that was asked to stop keeps its `live` slot until it has
//! really finished, so a resumed download never races its predecessor on the same part file.

use crate::error::{Error, Result};
use crate::limiter::Limiter;
use crate::model::{
    AddRequest, Download, HttpResume, Kind, Record, Settings, State, StoredSettings, TorrentRecord,
};
use crate::store::Store;
use crate::{filename, http, torrent};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

const DEFAULT_CONNECTIONS: u32 = 8;
const MAX_CONNECTIONS: u32 = 32;
const DEFAULT_MAX_ACTIVE: usize = 3;
const MAX_MAX_ACTIVE: usize = 64;
const SHUTDOWN_GRACE: Duration = Duration::from_secs(8);
/// Persist progress every this many ticks.
const PERSIST_EVERY_TICKS: u32 = 4;

/// Engine knobs. Defaults suit production; tests shrink the timings.
#[derive(Debug, Clone)]
pub struct Tuning {
    pub max_redirects: usize,
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    /// Consecutive transient failures tolerated per segment (or probe) before the download fails.
    pub max_retries: u32,
    pub retry_base: Duration,
    /// A running segment is only split when at least twice this many bytes remain.
    pub min_split: u64,
    /// Initial segments are at least this large.
    pub min_segment: u64,
    /// Bytes buffered per connection before a positional write.
    pub flush_bytes: usize,
    /// Progress/speed sampling interval.
    pub tick: Duration,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            max_redirects: 10,
            connect_timeout: Duration::from_secs(15),
            read_timeout: Duration::from_secs(30),
            max_retries: 6,
            retry_base: Duration::from_millis(500),
            min_split: 512 * 1024,
            min_segment: 1024 * 1024,
            flush_bytes: 256 * 1024,
            tick: Duration::from_millis(500),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TorrentConfig {
    /// Join the mainline DHT (needed to resolve magnets without trackers).
    pub enable_dht: bool,
    /// Ports tried, in order, for incoming peer connections.
    pub listen_ports: Range<u16>,
}

impl Default for TorrentConfig {
    fn default() -> Self {
        Self {
            enable_dht: true,
            listen_ports: 42000..42100,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Where records, settings, `.torrent` copies and the DHT table live.
    pub state_dir: PathBuf,
    /// Where downloads go when `dir` is not given.
    pub default_dir: PathBuf,
    /// Initial `max_active`, overridden by persisted settings.
    pub max_active: usize,
    pub tuning: Tuning,
    pub torrent: TorrentConfig,
}

impl Config {
    pub fn new(state_dir: PathBuf, default_dir: PathBuf) -> Self {
        Self {
            state_dir,
            default_dir,
            max_active: DEFAULT_MAX_ACTIVE,
            tuning: Tuning::default(),
            torrent: TorrentConfig::default(),
        }
    }

    /// Per-user locations: state under the OpenWindow data dir, downloads in `~/Downloads`.
    pub fn for_user() -> Self {
        Self::new(
            openwindow_config::data_dir().join("downloads"),
            openwindow_config::default_downloads_dir(),
        )
    }
}

/// One contiguous byte range being fetched. `committed` is the first byte not yet on its way to
/// disk, `pos` the first byte not yet received.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Seg {
    pub start: u64,
    pub end: u64,
    pub pos: u64,
    pub committed: u64,
    pub active: bool,
}

/// Why a running task was told to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    Pause,
    Cancel,
    Remove { delete_file: bool },
    Shutdown,
}

/// What a transfer reported when it returned on its own.
#[derive(Debug)]
pub(crate) enum Outcome {
    Completed,
    /// Stopped because the cancellation token fired; the stop reason says what to do next.
    Cancelled,
    Failed(String),
}

/// Runtime state of one running transfer.
pub(crate) struct Live {
    /// Open connections (HTTP) or connected peers (torrent).
    pub connections: AtomicU32,
    /// Bytes received so far (torrent progress; HTTP derives it from `segments`).
    pub torrent_bytes: AtomicU64,
    pub segments: Mutex<Vec<Seg>>,
    pub cancel: CancellationToken,
    stop: Mutex<Option<Stop>>,
}

impl Live {
    fn new() -> Self {
        Self {
            connections: AtomicU32::new(0),
            torrent_bytes: AtomicU64::new(0),
            segments: Mutex::new(Vec::new()),
            cancel: CancellationToken::new(),
            stop: Mutex::new(None),
        }
    }

    pub fn stop_reason(&self) -> Option<Stop> {
        *self.stop.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn request_stop(&self, reason: Stop) {
        {
            let mut stop = self.stop.lock().unwrap_or_else(PoisonError::into_inner);
            stop.get_or_insert(reason);
        }
        self.cancel.cancel();
    }
}

struct Entry {
    record: Record,
    live: Option<Arc<Live>>,
    speed: u64,
    /// Removed by the user; hidden while its task winds down.
    removed: bool,
}

struct Table {
    entries: HashMap<String, Entry>,
    max_active: usize,
}

pub(crate) struct Inner {
    pub cfg: Config,
    pub client: reqwest::Client,
    pub limiter: Limiter,
    pub torrents: torrent::Engine,
    pub rt: Handle,
    store: Store,
    table: Mutex<Table>,
    closing: std::sync::atomic::AtomicBool,
}

#[derive(Clone)]
pub struct Manager {
    inner: Arc<Inner>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn new_id() -> String {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!(
        "{millis:012x}{:04x}",
        SEQ.fetch_add(1, Ordering::Relaxed) & 0xffff
    )
}

fn validate_dir(raw: &str) -> Result<PathBuf> {
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(Error::InvalidRequest(
            "`dir` must be an absolute path".into(),
        ));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(Error::InvalidRequest("`dir` must not contain `..`".into()));
    }
    Ok(path)
}

/// A caller-chosen name must already be a single path component; it is then made portable.
fn validate_filename(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(Error::InvalidRequest("`filename` must not be empty".into()));
    }
    if trimmed.contains(['/', '\\']) || trimmed == "." || trimmed == ".." || trimmed.contains('\0')
    {
        return Err(Error::InvalidRequest(
            "`filename` must be a plain file name without path separators".into(),
        ));
    }
    Ok(filename::sanitize_filename(trimmed))
}

enum Source {
    Http(url::Url),
    Magnet { name: Option<String> },
    TorrentUrl(url::Url),
    TorrentFile(PathBuf),
}

fn classify(raw: &str) -> Result<Source> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(Error::InvalidRequest("`url` must not be empty".into()));
    }
    if raw.len() >= 7 && raw[..7].eq_ignore_ascii_case("magnet:") {
        let url = url::Url::parse(raw)
            .map_err(|e| Error::InvalidRequest(format!("invalid magnet link: {e}")))?;
        let mut has_hash = false;
        let mut name = None;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "xt" if value.starts_with("urn:btih:") => has_hash = true,
                "dn" => name = Some(value.into_owned()),
                _ => {}
            }
        }
        if !has_hash {
            return Err(Error::InvalidRequest(
                "magnet link has no `xt=urn:btih:` info hash".into(),
            ));
        }
        return Ok(Source::Magnet { name });
    }
    let is_torrent_name = |s: &str| s.to_ascii_lowercase().ends_with(".torrent");
    match url::Url::parse(raw) {
        // One-letter schemes are Windows drive letters.
        Ok(url) if url.scheme().len() > 1 => match url.scheme() {
            "http" | "https" => {
                http::parse_http_url(raw)?;
                if is_torrent_name(url.path()) {
                    Ok(Source::TorrentUrl(url))
                } else {
                    Ok(Source::Http(url))
                }
            }
            other => Err(Error::UnsupportedScheme(other.to_string())),
        },
        _ => {
            let path = PathBuf::from(raw);
            if path.is_absolute() && is_torrent_name(raw) {
                Ok(Source::TorrentFile(path))
            } else {
                Err(Error::InvalidRequest(
                    "`url` must be an http(s) URL, a magnet link or an absolute .torrent path"
                        .into(),
                ))
            }
        }
    }
}

impl Manager {
    /// Open (and reload) the download state under `cfg.state_dir`. Interrupted downloads are
    /// queued again; `rt` runs every transfer.
    pub fn open(cfg: Config, rt: Handle) -> Result<Self> {
        let store = Store::open(cfg.state_dir.clone())?;
        let stored = store.load_settings();
        let client = http::build_client(&cfg.tuning)
            .map_err(|e| Error::InvalidRequest(format!("cannot build HTTP client: {e}")))?;
        let limit = stored.as_ref().and_then(|s| s.limit);
        let max_active = stored
            .as_ref()
            .map_or(cfg.max_active, |s| s.max_active)
            .clamp(1, MAX_MAX_ACTIVE);
        let (records, skipped) = store.load_all()?;
        for problem in skipped {
            eprintln!("openwindow-downloads: skipping unreadable record {problem}");
        }
        let mut entries = HashMap::new();
        for mut record in records {
            match record.state {
                State::Downloading => record.state = State::Queued,
                // Seeding does not survive a restart; `resume` starts it again.
                State::Seeding => record.state = State::Completed,
                _ => {}
            }
            entries.insert(
                record.id.clone(),
                Entry {
                    record,
                    live: None,
                    speed: 0,
                    removed: false,
                },
            );
        }
        let inner = Arc::new(Inner {
            torrents: torrent::Engine::new(),
            limiter: Limiter::new(limit),
            client,
            rt,
            store,
            table: Mutex::new(Table {
                entries,
                max_active,
            }),
            closing: std::sync::atomic::AtomicBool::new(false),
            cfg,
        });
        {
            let mut table = inner.table();
            inner.schedule_locked(&mut table);
        }
        Ok(Self { inner })
    }

    pub fn add(&self, request: AddRequest) -> Result<Download> {
        let inner = &self.inner;
        if inner.closing.load(Ordering::Relaxed) {
            return Err(Error::InvalidState(
                "the download manager is shutting down".into(),
            ));
        }
        let source = classify(&request.url)?;
        let dir = match request.dir.as_deref() {
            Some(raw) => validate_dir(raw)?,
            None => inner.cfg.default_dir.clone(),
        };
        let user_name = request
            .filename
            .as_deref()
            .map(validate_filename)
            .transpose()?;
        if user_name.is_some() && !matches!(source, Source::Http(_)) {
            return Err(Error::InvalidRequest(
                "`filename` is only supported for HTTP downloads; torrents name their own files"
                    .into(),
            ));
        }
        for peer in request.peers.iter().flatten() {
            peer.parse::<std::net::SocketAddr>().map_err(|_| {
                Error::InvalidRequest(format!("peer `{peer}` is not an `ip:port` address"))
            })?;
        }
        let connections = request.connections.unwrap_or(DEFAULT_CONNECTIONS);
        if connections == 0 || connections > MAX_CONNECTIONS {
            return Err(Error::InvalidRequest(format!(
                "`connections` must be between 1 and {MAX_CONNECTIONS}"
            )));
        }
        let headers: BTreeMap<String, String> = request.headers.unwrap_or_default();
        http::build_headers(&headers)?;
        let id = new_id();
        let mut record = Record {
            id: id.clone(),
            kind: Kind::Http,
            url: request.url.trim().to_string(),
            dir,
            filename: String::new(),
            user_filename: user_name.is_some(),
            state: State::Queued,
            total: None,
            downloaded: 0,
            error: None,
            created_at: now_secs(),
            connections,
            headers,
            http: None,
            torrent: None,
            files: None,
        };
        match source {
            Source::Http(url) => {
                record.filename = user_name
                    .or_else(|| filename::from_url(&url).map(|n| filename::sanitize_filename(&n)))
                    .unwrap_or_else(|| filename::sanitize_filename(""));
                record.http = None;
            }
            Source::Magnet { name } => {
                record.kind = Kind::Torrent;
                record.headers.clear();
                record.filename = user_name
                    .or_else(|| name.map(|n| filename::sanitize_filename(&n)))
                    .unwrap_or_else(|| format!("torrent-{id}"));
                record.torrent = Some(TorrentRecord {
                    peers: request.peers.unwrap_or_default(),
                    ..TorrentRecord::default()
                });
            }
            Source::TorrentUrl(url) => {
                record.kind = Kind::Torrent;
                record.filename = user_name
                    .or_else(|| filename::from_url(&url).map(|n| filename::sanitize_filename(&n)))
                    .unwrap_or_else(|| format!("torrent-{id}"));
                record.torrent = Some(TorrentRecord {
                    peers: request.peers.unwrap_or_default(),
                    ..TorrentRecord::default()
                });
            }
            Source::TorrentFile(path) => {
                record.kind = Kind::Torrent;
                record.headers.clear();
                let bytes = torrent::read_torrent_file(&path)?;
                let info = torrent::parse(&bytes)?;
                let copy = inner.store.torrents_dir().join(format!("{id}.torrent"));
                std::fs::write(&copy, &bytes)?;
                record.filename = user_name.unwrap_or_else(|| info.name.clone());
                record.total = Some(info.total);
                record.files = Some(info.files);
                record.torrent = Some(TorrentRecord {
                    info_hash: Some(info.info_hash),
                    metainfo_file: Some(copy.to_string_lossy().into_owned()),
                    peers: request.peers.unwrap_or_default(),
                });
            }
        }
        inner.store.save(&record)?;
        let mut table = inner.table();
        table.entries.insert(
            id.clone(),
            Entry {
                record,
                live: None,
                speed: 0,
                removed: false,
            },
        );
        inner.schedule_locked(&mut table);
        inner.view(&table, &id)
    }

    pub fn list(&self) -> Vec<Download> {
        let table = self.inner.table();
        let mut ids: Vec<&String> = table
            .entries
            .iter()
            .filter(|(_, e)| !e.removed)
            .map(|(id, _)| id)
            .collect();
        ids.sort();
        ids.into_iter()
            .map(|id| Inner::download(&table.entries[id]))
            .collect()
    }

    pub fn get(&self, id: &str) -> Result<Download> {
        let table = self.inner.table();
        self.inner.view(&table, id)
    }

    pub fn pause(&self, id: &str) -> Result<Download> {
        let inner = &self.inner;
        let mut table = inner.table();
        let entry = Inner::visible_mut(&mut table, id)?;
        match entry.record.state {
            State::Paused => {}
            State::Queued => entry.record.state = State::Paused,
            State::Downloading | State::Seeding => {
                // A seeding torrent has nothing left to download: stopping it just completes it.
                entry.record.state = if entry.record.state == State::Seeding {
                    State::Completed
                } else {
                    State::Paused
                };
                entry.speed = 0;
                if let Some(live) = &entry.live {
                    live.request_stop(Stop::Pause);
                }
            }
            State::Completed | State::Failed => {
                return Err(Error::InvalidState(format!(
                    "cannot pause a {} download",
                    state_name(entry.record.state)
                )))
            }
        }
        inner.save_entry(id, &table);
        inner.schedule_locked(&mut table);
        inner.view(&table, id)
    }

    pub fn resume(&self, id: &str) -> Result<Download> {
        let inner = &self.inner;
        let mut table = inner.table();
        let entry = Inner::visible_mut(&mut table, id)?;
        match entry.record.state {
            State::Paused | State::Failed => {
                entry.record.state = State::Queued;
                entry.record.error = None;
            }
            // A finished torrent resumes by seeding again.
            State::Completed if entry.record.kind == Kind::Torrent => {
                entry.record.state = State::Queued;
            }
            State::Completed => {
                return Err(Error::InvalidState(
                    "the download is already completed".into(),
                ))
            }
            State::Queued | State::Downloading | State::Seeding => {}
        }
        inner.save_entry(id, &table);
        inner.schedule_locked(&mut table);
        inner.view(&table, id)
    }

    /// Stop the download and discard its partial data; it stays listed as failed (`cancelled`).
    pub fn cancel(&self, id: &str) -> Result<Download> {
        let inner = &self.inner;
        let mut table = inner.table();
        let entry = Inner::visible_mut(&mut table, id)?;
        if matches!(entry.record.state, State::Completed | State::Seeding) {
            return Err(Error::InvalidState(
                "the download is already completed; use remove instead".into(),
            ));
        }
        entry.record.state = State::Failed;
        entry.record.error = Some("cancelled".into());
        entry.speed = 0;
        match &entry.live {
            Some(live) => live.request_stop(Stop::Cancel),
            None => {
                let record = entry.record.clone();
                inner.dispose(&record, false);
                Inner::reset_progress(&mut entry.record);
            }
        }
        inner.save_entry(id, &table);
        inner.schedule_locked(&mut table);
        inner.view(&table, id)
    }

    /// Forget the download. Unfinished data is always discarded; a finished file only with
    /// `delete_file`.
    pub fn remove(&self, id: &str, delete_file: bool) -> Result<()> {
        let inner = &self.inner;
        let mut table = inner.table();
        let entry = Inner::visible_mut(&mut table, id)?;
        if let Some(live) = &entry.live {
            // The task deletes the data and the entry once it has stopped.
            entry.removed = true;
            live.request_stop(Stop::Remove { delete_file });
            inner.store.delete(id)?;
        } else {
            let record = entry.record.clone();
            inner.store.delete(id)?;
            inner.dispose(&record, delete_file);
            table.entries.remove(id);
        }
        inner.schedule_locked(&mut table);
        Ok(())
    }

    pub fn set_limit(&self, bytes_per_sec: Option<u64>) -> Result<Settings> {
        let inner = &self.inner;
        let limit = bytes_per_sec.filter(|v| *v > 0);
        inner.limiter.set_rate(limit);
        inner.torrents.set_limit(limit);
        let table = inner.table();
        inner.store.save_settings(&StoredSettings {
            limit,
            max_active: table.max_active,
        })?;
        Ok(inner.settings(&table))
    }

    pub fn set_max_active(&self, count: usize) -> Result<Settings> {
        if count == 0 || count > MAX_MAX_ACTIVE {
            return Err(Error::InvalidRequest(format!(
                "`count` must be between 1 and {MAX_MAX_ACTIVE}"
            )));
        }
        let inner = &self.inner;
        let mut table = inner.table();
        table.max_active = count;
        inner.store.save_settings(&StoredSettings {
            limit: inner.limiter.rate(),
            max_active: count,
        })?;
        inner.schedule_locked(&mut table);
        Ok(inner.settings(&table))
    }

    pub fn settings(&self) -> Settings {
        let table = self.inner.table();
        self.inner.settings(&table)
    }

    /// Stop every transfer, flush state and close the torrent session. Interrupted downloads
    /// resume on the next [`Manager::open`].
    pub async fn shutdown(&self) {
        let inner = &self.inner;
        inner.closing.store(true, Ordering::Relaxed);
        {
            let table = inner.table();
            for entry in table.entries.values() {
                if let Some(live) = &entry.live {
                    live.request_stop(Stop::Shutdown);
                }
            }
        }
        let deadline = tokio::time::Instant::now() + SHUTDOWN_GRACE;
        while tokio::time::Instant::now() < deadline {
            let busy = inner.table().entries.values().any(|e| e.live.is_some());
            if !busy {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        {
            let table = inner.table();
            for id in table.entries.keys() {
                inner.save_entry(id, &table);
            }
        }
        inner.torrents.shutdown().await;
    }
}

fn state_name(state: State) -> &'static str {
    match state {
        State::Queued => "queued",
        State::Downloading => "downloading",
        State::Paused => "paused",
        State::Completed => "completed",
        State::Failed => "failed",
        State::Seeding => "seeding",
    }
}

fn delete_path(path: &Path) {
    let result = match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "openwindow-downloads: cannot delete {}: {e}",
                path.display()
            );
        }
    }
}

impl Inner {
    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn torrents_dir(&self) -> PathBuf {
        self.store.torrents_dir()
    }

    pub(crate) fn dht_file(&self) -> PathBuf {
        self.store.dht_file()
    }

    fn visible_mut<'a>(table: &'a mut Table, id: &str) -> Result<&'a mut Entry> {
        table
            .entries
            .get_mut(id)
            .filter(|e| !e.removed)
            .ok_or_else(|| Error::NotFound(id.to_string()))
    }

    fn view(&self, table: &Table, id: &str) -> Result<Download> {
        table
            .entries
            .get(id)
            .filter(|e| !e.removed)
            .map(Self::download)
            .ok_or_else(|| Error::NotFound(id.to_string()))
    }

    fn download(entry: &Entry) -> Download {
        let record = &entry.record;
        Download {
            id: record.id.clone(),
            kind: record.kind,
            url: record.url.clone(),
            filename: record.filename.clone(),
            path: record.path().to_string_lossy().into_owned(),
            state: record.state,
            total: record.total,
            downloaded: record.downloaded,
            speed: if record.state.is_running() {
                entry.speed
            } else {
                0
            },
            connections: entry
                .live
                .as_ref()
                .map_or(0, |l| l.connections.load(Ordering::Relaxed)),
            error: record.error.clone(),
            created_at: record.created_at,
            files: record.files.clone(),
        }
    }

    fn settings(&self, table: &Table) -> Settings {
        Settings {
            limit: self.limiter.rate(),
            max_active: table.max_active,
            default_dir: self.cfg.default_dir.to_string_lossy().into_owned(),
        }
    }

    fn persist(&self, record: &Record) {
        if let Err(e) = self.store.save(record) {
            eprintln!("openwindow-downloads: cannot persist {}: {e}", record.id);
        }
    }

    fn save_entry(&self, id: &str, table: &Table) {
        if let Some(entry) = table.entries.get(id) {
            if !entry.removed {
                self.persist(&entry.record);
            }
        }
    }

    fn reset_progress(record: &mut Record) {
        record.downloaded = 0;
        record.http = None;
    }

    /// Discard what an idle (not running) download left behind. A finished file survives unless
    /// `delete_final` is set; unfinished data never does.
    fn dispose(self: &Arc<Self>, record: &Record, delete_final: bool) {
        let finished = record.state == State::Completed;
        match record.kind {
            Kind::Http => {
                if !finished {
                    delete_path(&record.part_path());
                } else if delete_final {
                    delete_path(&record.path());
                }
            }
            Kind::Torrent => self
                .torrents
                .release(self, record, delete_final || !finished),
        }
    }

    /// Start queued downloads while slots are free. Seeding torrents do not take a slot.
    fn schedule_locked(self: &Arc<Self>, table: &mut Table) {
        if self.closing.load(Ordering::Relaxed) {
            return;
        }
        let mut active = table
            .entries
            .values()
            .filter(|e| !e.removed && e.live.is_some() && e.record.state == State::Downloading)
            .count();
        let mut queued: Vec<String> = table
            .entries
            .values()
            .filter(|e| !e.removed && e.live.is_none() && e.record.state == State::Queued)
            .map(|e| e.record.id.clone())
            .collect();
        queued.sort();
        for id in queued {
            let Some(entry) = table.entries.get_mut(&id) else {
                continue;
            };
            // A finished torrent being resumed starts as seeding, which costs no slot.
            let seeds = entry.record.kind == Kind::Torrent
                && entry
                    .record
                    .total
                    .is_some_and(|t| entry.record.downloaded >= t);
            if !seeds && active >= table.max_active {
                continue;
            }
            entry.record.state = if seeds {
                State::Seeding
            } else {
                State::Downloading
            };
            entry.record.error = None;
            let live = Arc::new(Live::new());
            entry.live = Some(live.clone());
            entry.speed = 0;
            self.persist(&entry.record);
            if !seeds {
                active += 1;
            }
            let inner = self.clone();
            self.rt.spawn(async move { inner.run_task(id, live).await });
        }
    }

    async fn run_task(self: Arc<Self>, id: String, live: Arc<Live>) {
        let kind = self.snapshot(&id).map(|r| r.kind);
        let cancel = live.cancel.clone();
        let outcome = match kind {
            None => Outcome::Cancelled,
            Some(kind) => {
                let transfer = async {
                    match kind {
                        Kind::Http => http::run(&self, &id, &live, &cancel).await,
                        Kind::Torrent => torrent::run(&self, &id, &live, &cancel).await,
                    }
                };
                tokio::select! {
                    outcome = transfer => outcome,
                    never = self.progress_loop(&id, &live, kind) => match never {},
                }
            }
        };
        self.finish_task(&id, &live, outcome);
    }

    /// Sample progress and speed, and persist resume state periodically. Never returns; the
    /// caller drops it when the transfer ends.
    async fn progress_loop(&self, id: &str, live: &Live, kind: Kind) -> std::convert::Infallible {
        let mut interval = tokio::time::interval(self.cfg.tuning.tick);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last: Option<(u64, tokio::time::Instant)> = None;
        let mut speed = 0.0f64;
        let mut ticks = 0u32;
        loop {
            interval.tick().await;
            ticks = ticks.wrapping_add(1);
            let bytes = match kind {
                Kind::Http => {
                    let segs = live.segments.lock().unwrap_or_else(PoisonError::into_inner);
                    if segs.is_empty() {
                        continue;
                    }
                    http::committed_bytes(&segs)
                }
                Kind::Torrent => live.torrent_bytes.load(Ordering::Relaxed),
            };
            let now = tokio::time::Instant::now();
            if let Some((prev_bytes, prev_at)) = last {
                let dt = now.duration_since(prev_at).as_secs_f64().max(0.001);
                let instant = bytes.saturating_sub(prev_bytes) as f64 / dt;
                speed = 0.5 * speed + 0.5 * instant;
            }
            last = Some((bytes, now));
            if kind == Kind::Http && ticks % PERSIST_EVERY_TICKS == 0 {
                self.persist_segments(id, live);
            }
            let mut table = self.table();
            if let Some(entry) = table.entries.get_mut(id).filter(|e| !e.removed) {
                entry.record.downloaded = bytes;
                entry.speed = speed as u64;
            }
        }
    }

    fn finish_task(self: &Arc<Self>, id: &str, live: &Arc<Live>, outcome: Outcome) {
        let stop = live.stop_reason();
        let completed = matches!(outcome, Outcome::Completed);
        // HTTP data is cleaned up here, once no connection can write any more. Torrents were
        // already released by their own task.
        if let (Some(Stop::Cancel | Stop::Remove { .. }), false) = (stop, completed) {
            if let Some(record) = self.snapshot(id).filter(|r| r.kind == Kind::Http) {
                delete_path(&record.part_path());
            }
        }
        let mut table = self.table();
        if let Some(entry) = table.entries.get_mut(id) {
            if entry.live.as_ref().is_some_and(|l| Arc::ptr_eq(l, live)) {
                entry.live = None;
                entry.speed = 0;
            }
            match stop {
                Some(Stop::Remove { .. }) => {
                    table.entries.remove(id);
                }
                _ if completed => {
                    entry.record.state = State::Completed;
                    entry.record.error = None;
                    self.persist(&entry.record);
                }
                Some(Stop::Cancel) => {
                    Self::reset_progress(&mut entry.record);
                    self.persist(&entry.record);
                }
                Some(Stop::Pause | Stop::Shutdown) => self.persist(&entry.record),
                None => {
                    if entry.record.state.is_running() {
                        entry.record.state = State::Failed;
                        entry.record.error = Some(match outcome {
                            Outcome::Failed(message) => message,
                            _ => "the transfer stopped unexpectedly".to_string(),
                        });
                    }
                    self.persist(&entry.record);
                }
            }
        }
        self.schedule_locked(&mut table);
    }

    // ---- helpers used by the transfer engines ----

    pub(crate) fn snapshot(&self, id: &str) -> Option<Record> {
        self.table().entries.get(id).map(|e| e.record.clone())
    }

    /// Mutate and persist a live record. Does nothing once the download was removed.
    pub(crate) fn update(&self, id: &str, change: impl FnOnce(&mut Record)) {
        let mut table = self.table();
        if let Some(entry) = table.entries.get_mut(id).filter(|e| !e.removed) {
            change(&mut entry.record);
            self.persist(&entry.record);
        }
    }

    /// Forget segment progress but keep ownership of the part file (restart in place).
    pub(crate) fn reset_http(&self, id: &str) {
        self.update(id, |r| {
            r.http = Some(HttpResume::default());
            r.downloaded = 0;
        });
    }

    pub(crate) fn persist_segments(&self, id: &str, live: &Live) {
        let (segments, bytes) = {
            let segs = live.segments.lock().unwrap_or_else(PoisonError::into_inner);
            if segs.is_empty() {
                return;
            }
            (http::to_segments(&segs), http::committed_bytes(&segs))
        };
        self.update(id, |r| {
            if let Some(resume) = r.http.as_mut() {
                resume.segments = segments;
            }
            r.downloaded = bytes;
        });
    }

    /// File names claimed by other downloads in `dir` (finished or still downloading).
    pub(crate) fn taken_names(&self, dir: &Path, exclude_id: &str) -> HashSet<String> {
        self.table()
            .entries
            .values()
            .filter(|e| e.record.id != exclude_id && e.record.dir == dir)
            .map(|e| e.record.filename.clone())
            .filter(|n| !n.is_empty())
            .collect()
    }

    /// Move the finished `.part` file to its final, collision-free name.
    pub(crate) fn finish_file(&self, id: &str) -> std::io::Result<String> {
        let record = self
            .snapshot(id)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "download removed"))?;
        let taken = self.taken_names(&record.dir, id);
        let name = filename::unique_name(&record.filename, |candidate| {
            taken.contains(candidate) || record.dir.join(candidate).exists()
        });
        std::fs::rename(record.part_path(), record.dir.join(&name))?;
        Ok(name)
    }

    /// Torrent runner: the data is complete and now being shared.
    pub(crate) fn mark_seeding(self: &Arc<Self>, id: &str) {
        let mut table = self.table();
        if let Some(entry) = table.entries.get_mut(id).filter(|e| !e.removed) {
            if entry.record.state == State::Downloading {
                entry.record.state = State::Seeding;
                self.persist(&entry.record);
            }
        }
        self.schedule_locked(&mut table);
    }
}
