//! Windows: the `IDesktopWallpaper` COM interface (Windows 8+), per monitor.

use super::{DisplayWallpaper, StaticBackend};
use crate::{Mode, WallpaperError};
use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    DesktopWallpaper, IDesktopWallpaper, DESKTOP_WALLPAPER_POSITION, DWPOS_CENTER, DWPOS_FILL,
    DWPOS_FIT, DWPOS_STRETCH, DWPOS_TILE,
};

pub struct WindowsBackend;

/// Initializes COM for the current thread; balanced on drop when this call initialized it.
struct ComGuard(bool);

impl ComGuard {
    fn new() -> Self {
        // S_OK and S_FALSE both require a matching CoUninitialize; RPC_E_CHANGED_MODE
        // (thread already initialized with another model) does not, and COM still works.
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn position(mode: Mode) -> DESKTOP_WALLPAPER_POSITION {
    match mode {
        Mode::Fill => DWPOS_FILL,
        Mode::Fit => DWPOS_FIT,
        Mode::Stretch => DWPOS_STRETCH,
        Mode::Center => DWPOS_CENTER,
        Mode::Tile => DWPOS_TILE,
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn take_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

fn err(context: &str, e: windows::core::Error) -> WallpaperError {
    WallpaperError::Backend(format!("{context}: {e}"))
}

fn monitors(wp: &IDesktopWallpaper) -> Result<Vec<String>, WallpaperError> {
    let count =
        unsafe { wp.GetMonitorDevicePathCount() }.map_err(|e| err("counting monitors", e))?;
    let mut ids = Vec::new();
    for i in 0..count {
        let id = take_string(
            unsafe { wp.GetMonitorDevicePathAt(i) }
                .map_err(|e| err("reading a monitor path", e))?,
        );
        ids.push(id);
    }
    Ok(ids)
}

impl StaticBackend for WindowsBackend {
    fn set(&self, path: &Path, display: Option<u64>, mode: Mode) -> Result<(), WallpaperError> {
        let _com = ComGuard::new();
        let wp: IDesktopWallpaper =
            unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
                .map_err(|e| err("creating IDesktopWallpaper", e))?;
        let image = wide(&path.to_string_lossy());
        let monitor_ids = monitors(&wp)?;
        let targets: Vec<Vec<u16>> = match display {
            // A null monitor id applies to every monitor.
            None => vec![vec![0]],
            Some(i) => {
                let id = usize::try_from(i)
                    .ok()
                    .and_then(|i| monitor_ids.get(i))
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| WallpaperError::NotFound(format!("display {i}")))?;
                vec![wide(id)]
            }
        };
        for target in &targets {
            let monitor = if display.is_none() {
                PCWSTR::null()
            } else {
                PCWSTR(target.as_ptr())
            };
            unsafe { wp.SetWallpaper(monitor, PCWSTR(image.as_ptr())) }
                .map_err(|e| err("SetWallpaper", e))?;
        }
        // The position is global to the desktop in IDesktopWallpaper.
        unsafe { wp.SetPosition(position(mode)) }.map_err(|e| err("SetPosition", e))?;
        Ok(())
    }

    fn get(&self) -> Result<Vec<DisplayWallpaper>, WallpaperError> {
        let _com = ComGuard::new();
        let wp: IDesktopWallpaper =
            unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
                .map_err(|e| err("creating IDesktopWallpaper", e))?;
        let mut out = Vec::new();
        for (i, id) in monitors(&wp)?.into_iter().enumerate() {
            if id.is_empty() {
                continue;
            }
            let wide_id = wide(&id);
            let current = unsafe { wp.GetWallpaper(PCWSTR(wide_id.as_ptr())) }
                .map(take_string)
                .unwrap_or_default();
            out.push(DisplayWallpaper {
                id: i as u64,
                path: (!current.is_empty()).then(|| PathBuf::from(current)),
            });
        }
        Ok(out)
    }
}
