//! Per-OS window backends behind one trait.
//!
//! Each OS implements [`WindowBackend`]. Capabilities an OS cannot provide return
//! [`PlatformError::Unsupported`] instead of pretending to work.

pub use multibit_layout::Rect;
use serde::{Deserialize, Serialize};

mod chord;
pub use chord::{Chord, ChordError};

mod keyboard;
pub use keyboard::{
    AppInfo, Handled, InputAction, InputEvent, InputSourceInfo, Key, KeyHandler, KeyKind,
    KeyboardBackend, KeyboardGuard, KeyboardType, ModFlags, UnsupportedKeyboard,
};

pub mod permissions;

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_hotkeys;
#[cfg(target_os = "macos")]
mod macos_keyboard;
/// ANSI virtual key code of a normalized [`Chord`] key name, for other macOS input modules.
#[cfg(target_os = "macos")]
pub use macos_hotkeys::key_code as macos_key_code;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("window management is not implemented for {0} yet")]
    Unsupported(&'static str),
    #[error("{0} permission is required: grant it to the process running multibitd")]
    PermissionDenied(&'static str),
    #[error("platform call failed: {0}")]
    Backend(String),
    /// The OS is supported but no usable window-management backend is available in this
    /// session (e.g. GNOME on Wayland); the message explains why.
    #[error("{0}")]
    Unavailable(String),
}

pub type WindowId = u64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: WindowId,
    pub pid: u32,
    pub app: String,
    pub title: String,
    pub frame: Rect,
    pub on_screen: bool,
}

/// Called (from a backend-owned thread) when windows, focus or displays may have changed.
pub type ChangeCallback = Box<dyn Fn() + Send + Sync + 'static>;

/// Keeps a [`WindowBackend::watch`] subscription alive; dropping it stops the notifications.
// The field is never read: it exists so that dropping the guard drops the backend handle.
#[allow(dead_code)]
pub struct WatchGuard(Box<dyn std::any::Any + Send>);

impl WatchGuard {
    pub fn new(inner: impl std::any::Any + Send) -> Self {
        Self(Box::new(inner))
    }
}

pub trait WindowBackend: Send + Sync {
    /// Normal application windows (layer 0), front to back. Read-only; needs no permission.
    fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError>;

    /// Standard, non-minimized, non-fullscreen windows that can be tiled.
    fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError>;

    /// Ids of windows that still exist but cannot be enumerated or moved right now because they
    /// live on another native desktop (macOS Space), are minimized or belong to a hidden app.
    /// Callers keep their state for these instead of treating them as closed.
    fn unreachable_windows(&self) -> Result<Vec<WindowId>, PlatformError> {
        Ok(Vec::new())
    }

    /// Move/resize windows. Windows that no longer exist are skipped silently.
    fn set_frames(&self, frames: &[(WindowId, Rect)]) -> Result<(), PlatformError>;

    /// Raise a window and give it keyboard focus.
    fn focus_window(&self, id: WindowId) -> Result<(), PlatformError>;

    /// The window that currently has keyboard focus, if any.
    fn focused_window(&self) -> Result<Option<WindowId>, PlatformError>;

    /// Usable area of the primary display (excludes the menu bar), in the same coordinate
    /// space as window frames.
    fn display_area(&self) -> Result<Rect, PlatformError>;

    /// Every display. Default: the primary display only, from `display_area`.
    fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        Ok(vec![DisplayInfo {
            id: 0,
            primary: true,
            area: self.display_area()?,
        }])
    }

    /// Tiling stopped: hand windows back to the host. Backends that had to float windows of a
    /// tiling compositor (Hyprland, Sway) tile them again; everything else has nothing to do.
    fn release(&self) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Subscribe to OS notifications about window, focus and display changes so callers can
    /// react immediately instead of polling. Coalescing is the caller's job. Backends without
    /// notifications return `Unsupported` and callers keep polling.
    fn watch(&self, _on_change: ChangeCallback) -> Result<WatchGuard, PlatformError> {
        Err(PlatformError::Unsupported("window change notifications"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DisplayInfo {
    pub id: u64,
    pub primary: bool,
    /// Usable area (excludes menu bar / taskbar / panels) in the same coordinate space as
    /// window frames.
    pub area: Rect,
}

/// A hotkey to listen for. `id` is chosen by the caller and echoed back on trigger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyBinding {
    pub id: u32,
    pub chord: Chord,
}

pub type HotkeyCallback = Box<dyn Fn(u32) + Send + Sync + 'static>;

/// Keeps global hotkeys registered; dropping it unregisters them and stops the listener.
// The field is never read: it exists so that dropping the guard drops the backend handle.
#[allow(dead_code)]
pub struct HotkeyGuard(Box<dyn std::any::Any + Send>);

impl HotkeyGuard {
    pub fn new(inner: impl std::any::Any + Send) -> Self {
        Self(Box::new(inner))
    }
}

pub trait HotkeyBackend: Send + Sync {
    /// Register global hotkeys. `on_trigger` runs on a backend-owned thread with the binding
    /// id. The chord is consumed (not passed to the focused app) where the OS allows it.
    /// Fails with `PlatformError::PermissionDenied` when the OS requires a permission.
    fn register(
        &self,
        bindings: Vec<HotkeyBinding>,
        on_trigger: HotkeyCallback,
    ) -> Result<HotkeyGuard, PlatformError>;
}

pub struct UnsupportedHotkeys(pub &'static str);

impl HotkeyBackend for UnsupportedHotkeys {
    fn register(
        &self,
        _bindings: Vec<HotkeyBinding>,
        _on_trigger: HotkeyCallback,
    ) -> Result<HotkeyGuard, PlatformError> {
        Err(PlatformError::Unsupported(self.0))
    }
}

pub struct UnsupportedBackend(pub &'static str);

impl WindowBackend for UnsupportedBackend {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        Err(PlatformError::Unsupported(self.0))
    }

    fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        Err(PlatformError::Unsupported(self.0))
    }

    fn set_frames(&self, _frames: &[(WindowId, Rect)]) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(self.0))
    }

    fn focus_window(&self, _id: WindowId) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(self.0))
    }

    fn focused_window(&self) -> Result<Option<WindowId>, PlatformError> {
        Err(PlatformError::Unsupported(self.0))
    }

    fn display_area(&self) -> Result<Rect, PlatformError> {
        Err(PlatformError::Unsupported(self.0))
    }
}

pub fn default_hotkeys() -> Box<dyn HotkeyBackend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos_hotkeys::MacHotkeys)
    }
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsHotkeys)
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LinuxHotkeys)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Box::new(UnsupportedHotkeys("this OS"))
    }
}

pub fn default_keyboard() -> Box<dyn KeyboardBackend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos_keyboard::MacKeyboard)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(UnsupportedKeyboard("key remapping on this OS"))
    }
}

pub fn default_backend() -> Box<dyn WindowBackend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacBackend)
    }
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsBackend)
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LinuxBackend::detect())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Box::new(UnsupportedBackend("this OS"))
    }
}
