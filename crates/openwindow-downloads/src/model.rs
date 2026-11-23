//! Wire-visible and persisted data types.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Http,
    Torrent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Queued,
    Downloading,
    Paused,
    Completed,
    Failed,
    Seeding,
}

impl State {
    /// States that hold a running task.
    pub fn is_running(self) -> bool {
        matches!(self, State::Downloading | State::Seeding)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
}

/// What `downloads.*` returns for one download.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Download {
    pub id: String,
    pub kind: Kind,
    pub url: String,
    pub filename: String,
    pub path: String,
    pub state: State,
    pub total: Option<u64>,
    pub downloaded: u64,
    pub speed: u64,
    pub connections: u32,
    pub error: Option<String>,
    pub created_at: u64,
    pub files: Option<Vec<FileEntry>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Settings {
    /// Global HTTP limit in bytes/s (also applied to torrents); `None` = unlimited.
    pub limit: Option<u64>,
    pub max_active: usize,
    pub default_dir: String,
}

/// Parameters of `downloads.add`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddRequest {
    pub url: String,
    pub dir: Option<String>,
    pub filename: Option<String>,
    pub connections: Option<u32>,
    pub headers: Option<BTreeMap<String, String>>,
    /// Torrents only: `ip:port` peers to try before DHT/tracker discovery.
    pub peers: Option<Vec<String>>,
}

/// One contiguous byte range of an HTTP download. `pos` is the first byte not yet committed to
/// disk; the range is complete when `pos == end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub pos: u64,
}

/// State needed to resume an HTTP download.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpResume {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub ranged: bool,
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorrentRecord {
    pub info_hash: Option<String>,
    /// `.torrent` copy under the state directory, once metadata is known.
    pub metainfo_file: Option<String>,
    #[serde(default)]
    pub peers: Vec<String>,
}

/// Everything persisted about a download (one JSON file per record).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub kind: Kind,
    pub url: String,
    pub dir: PathBuf,
    pub filename: String,
    /// The caller chose the filename; do not replace it from response headers.
    pub user_filename: bool,
    pub state: State,
    pub total: Option<u64>,
    pub downloaded: u64,
    pub error: Option<String>,
    pub created_at: u64,
    pub connections: u32,
    /// Request headers (may hold credentials; the state directory is user-private).
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub http: Option<HttpResume>,
    pub torrent: Option<TorrentRecord>,
    pub files: Option<Vec<FileEntry>>,
}

impl Record {
    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.filename)
    }

    pub fn part_path(&self) -> PathBuf {
        part_path(&self.dir, &self.filename)
    }
}

pub fn part_path(dir: &std::path::Path, filename: &str) -> PathBuf {
    dir.join(format!("{filename}.part"))
}

/// Persisted manager settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSettings {
    pub limit: Option<u64>,
    pub max_active: usize,
}
