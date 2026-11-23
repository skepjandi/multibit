//! Where the daemon listens. Unix: a socket file in the per-user runtime/temp dir.
//! Windows: a namespaced pipe name.
//!
//! The unix socket lives in a `openwindow/` directory created with mode 0700, because the
//! daemon can terminate processes and fchmod on sockets is not portable (fails on macOS).

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// Filesystem path of a unix domain socket.
    Path(String),
    /// Name in the OS local-socket namespace (Windows named pipes).
    Namespaced(String),
}

pub fn endpoint() -> Endpoint {
    #[cfg(windows)]
    {
        Endpoint::Namespaced("openwindow".to_string())
    }
    #[cfg(not(windows))]
    {
        let dir = std::env::var("XDG_RUNTIME_DIR")
            .or_else(|_| std::env::var("TMPDIR"))
            .unwrap_or_else(|_| "/tmp".to_string());
        Endpoint::Path(format!(
            "{}/openwindow/openwindow.sock",
            dir.trim_end_matches('/')
        ))
    }
}

/// Create the socket's private parent directory (mode 0700) and clear a stale socket file left
/// by a daemon that died. Errors if another daemon is already answering. No-op for namespaced
/// endpoints.
pub fn prepare(endpoint: &Endpoint) -> std::io::Result<()> {
    #[cfg(unix)]
    if let Endpoint::Path(path) = endpoint {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let dir = std::path::Path::new(path)
            .parent()
            .ok_or_else(|| std::io::Error::other("socket path has no parent"))?;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        if std::path::Path::new(path).exists() {
            if std::os::unix::net::UnixStream::connect(path).is_ok() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AddrInUse,
                    "another openwindowd is already running",
                ));
            }
            std::fs::remove_file(path)?;
        }
    }
    let _ = endpoint;
    Ok(())
}
