//! Static (image) wallpaper backends, one per OS.
//!
//! Display ids are zero-based indexes in the OS display order (macOS `NSScreen.screens`,
//! Windows `IDesktopWallpaper` monitor order, compositor output order on Linux). The live
//! renderer uses the same indexes (Qt `QGuiApplication::screens()`).

use crate::{Mode, WallpaperError};
use std::path::{Path, PathBuf};

pub mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayWallpaper {
    pub id: u64,
    /// `None` when the OS cannot report the current wallpaper of this display.
    pub path: Option<PathBuf>,
}

pub trait StaticBackend: Send + Sync {
    /// Sets an image (absolute path, already validated) on one display or all (`None`).
    /// Combinations the OS cannot express are errors, never silent substitutions.
    fn set(&self, path: &Path, display: Option<u64>, mode: Mode) -> Result<(), WallpaperError>;

    /// Every display with its current wallpaper where the OS can tell.
    fn get(&self) -> Result<Vec<DisplayWallpaper>, WallpaperError>;
}

/// The backend for the OS this binary was built for.
pub fn default_backend() -> Box<dyn StaticBackend> {
    #[cfg(target_os = "macos")]
    return Box::new(macos::MacBackend);
    #[cfg(target_os = "windows")]
    return Box::new(windows::WindowsBackend);
    #[cfg(target_os = "linux")]
    return Box::new(linux::LinuxBackend::from_process());
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    return Box::new(Unsupported);
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
struct Unsupported;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
impl StaticBackend for Unsupported {
    fn set(&self, _: &Path, _: Option<u64>, _: Mode) -> Result<(), WallpaperError> {
        Err(WallpaperError::Unsupported(
            "static wallpapers are not supported on this OS".into(),
        ))
    }
    fn get(&self) -> Result<Vec<DisplayWallpaper>, WallpaperError> {
        Err(WallpaperError::Unsupported(
            "static wallpapers are not supported on this OS".into(),
        ))
    }
}
