//! Typed errors for the download manager.

use std::io;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    InvalidRequest(String),
    #[error("unsupported URL scheme `{0}`: only http, https, magnet links and .torrent files are accepted")]
    UnsupportedScheme(String),
    #[error("no such download: {0}")]
    NotFound(String),
    #[error("{0}")]
    InvalidState(String),
    #[error("i/o error: {0}")]
    Io(#[from] io::Error),
    #[error("state file error: {0}")]
    State(#[from] serde_json::Error),
    #[error("torrent error: {0}")]
    Torrent(String),
}

pub type Result<T> = std::result::Result<T, Error>;
