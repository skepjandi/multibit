//! Error type shared by every wallpaper component. Rendered as a plain string on the wire.

use std::io;

#[derive(Debug, thiserror::Error)]
pub enum WallpaperError {
    /// The request itself is wrong (bad path, unknown mode, traversal attempt, ...).
    #[error("{0}")]
    InvalidArgument(String),
    /// The request is valid but this OS, desktop environment or tool cannot do it.
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("not found: {0}")]
    NotFound(String),
    /// An OS API or external tool failed.
    #[error("{0}")]
    Backend(String),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },
}

impl WallpaperError {
    pub fn io(context: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}
