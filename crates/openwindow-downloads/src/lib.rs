//! Download manager: segmented, resumable HTTP(S) downloads plus BitTorrent (magnet links and
//! `.torrent` files), with a queue, a global speed limit and persistence across restarts.
//!
//! [`Manager`] is a synchronous facade; transfers run as tasks on the tokio runtime handed to
//! [`Manager::open`].

mod error;
pub mod filename;
mod http;
mod limiter;
mod manager;
pub mod model;
mod service;
mod store;
mod torrent;

pub use error::{Error, Result};
pub use manager::{Config, Manager, TorrentConfig, Tuning};
pub use model::{AddRequest, Download, FileEntry, Kind, Settings, State};
pub use service::DownloadsService;
