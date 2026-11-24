//! Linux backends: X11 (EWMH), Hyprland (IPC) and Sway (i3 IPC).
//!
//! The pure parts (protocol parsing, geometry, key tables, selection) and the IPC clients
//! compile everywhere under `cfg(test)` so they are unit-tested on any host; only the X11
//! code, which needs `x11rb`, is Linux-only.
// Under `cfg(test)` on non-Linux hosts the backends are compiled for their tests but nothing
// constructs them; on Linux everything is reachable through `default_backend()`.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

mod common;
mod detect;
mod ewmh;
mod hyprland;
mod i3ipc;
mod keys;
mod sway;
#[cfg(test)]
mod testutil;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
mod x11_hotkeys;

use crate::{
    DisplayInfo, HotkeyBackend, HotkeyBinding, HotkeyCallback, HotkeyGuard, PlatformError, Rect,
    WindowBackend, WindowId, WindowInfo,
};
use detect::{EnvSnapshot, Selection};

enum Inner {
    #[cfg(target_os = "linux")]
    X11(Box<x11::X11Backend>),
    Hyprland(hyprland::HyprlandBackend),
    Sway(sway::SwayBackend),
    Unavailable(String),
}

/// Window management on Linux, chosen once from the environment: Hyprland, then Sway, then X11.
pub struct LinuxBackend {
    inner: Inner,
}

impl LinuxBackend {
    pub fn detect() -> LinuxBackend {
        Self::from_selection(detect::select(&EnvSnapshot::from_process_env()))
    }

    fn from_selection(selection: Selection) -> Self {
        let inner = match selection {
            Selection::Hyprland { sockets } => {
                Inner::Hyprland(hyprland::HyprlandBackend::new(sockets))
            }
            Selection::Sway { socket } => Inner::Sway(sway::SwayBackend::new(socket)),
            #[cfg(target_os = "linux")]
            Selection::X11 => Inner::X11(Box::new(x11::X11Backend::new())),
            #[cfg(not(target_os = "linux"))]
            Selection::X11 => Inner::Unavailable("X11 is only supported on Linux".into()),
            Selection::Unavailable { details } => Inner::Unavailable(details),
        };
        Self { inner }
    }

    fn backend(&self) -> Result<&dyn WindowBackend, PlatformError> {
        match &self.inner {
            #[cfg(target_os = "linux")]
            Inner::X11(b) => Ok(b.as_ref()),
            Inner::Hyprland(b) => Ok(b),
            Inner::Sway(b) => Ok(b),
            Inner::Unavailable(details) => Err(PlatformError::Unavailable(details.clone())),
        }
    }
}

impl WindowBackend for LinuxBackend {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        self.backend()?.list_windows()
    }
    fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        self.backend()?.managed_windows()
    }
    fn set_frames(&self, frames: &[(WindowId, Rect)]) -> Result<(), PlatformError> {
        self.backend()?.set_frames(frames)
    }
    fn focus_window(&self, id: WindowId) -> Result<(), PlatformError> {
        self.backend()?.focus_window(id)
    }
    fn focused_window(&self) -> Result<Option<WindowId>, PlatformError> {
        self.backend()?.focused_window()
    }
    fn display_area(&self) -> Result<Rect, PlatformError> {
        self.backend()?.display_area()
    }
    fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        self.backend()?.displays()
    }
    fn release(&self) -> Result<(), PlatformError> {
        self.backend()?.release()
    }
}

/// Global hotkeys: grabbed through X11 where an X server is available. Wayland compositors
/// have no client-side global grab, so under Hyprland/Sway the user binds keys in the
/// compositor config to the `multibit` CLI instead.
pub struct LinuxHotkeys;

const HYPRLAND_HINT: &str = "global hotkeys cannot be grabbed by a client under Hyprland; add \
binds to ~/.config/hypr/hyprland.conf that call the CLI, for example:\n\
bind = SUPER, H, exec, multibit tiling focus left\n\
bind = SUPER, L, exec, multibit tiling focus right\n\
bind = SUPER, 1, exec, multibit tiling workspace 1\n\
bind = SUPER SHIFT, 1, exec, multibit tiling move-to-workspace 1\n\
bind = SUPER SHIFT, F, exec, multibit call tiling.layout '{\"layout\":\"tall\"}'";

const SWAY_HINT: &str = "global hotkeys cannot be grabbed by a client under Sway; add \
bindings to ~/.config/sway/config that call the CLI, for example:\n\
bindsym Mod4+h exec multibit tiling focus left\n\
bindsym Mod4+l exec multibit tiling focus right\n\
bindsym Mod4+1 exec multibit tiling workspace 1\n\
bindsym Mod4+Shift+1 exec multibit tiling move-to-workspace 1\n\
bindsym Mod4+Shift+f exec multibit call tiling.layout '{\"layout\":\"tall\"}'";

fn hotkey_selection(env: &EnvSnapshot) -> Result<(), PlatformError> {
    match detect::select(env) {
        Selection::Hyprland { .. } => Err(PlatformError::Unavailable(HYPRLAND_HINT.into())),
        Selection::Sway { .. } => Err(PlatformError::Unavailable(SWAY_HINT.into())),
        Selection::X11 => Ok(()),
        Selection::Unavailable { details } => Err(PlatformError::Unavailable(details)),
    }
}

impl HotkeyBackend for LinuxHotkeys {
    fn register(
        &self,
        bindings: Vec<HotkeyBinding>,
        on_trigger: HotkeyCallback,
    ) -> Result<HotkeyGuard, PlatformError> {
        hotkey_selection(&EnvSnapshot::from_process_env())?;
        register_x11(bindings, on_trigger)
    }
}

#[cfg(target_os = "linux")]
fn register_x11(
    bindings: Vec<HotkeyBinding>,
    on_trigger: HotkeyCallback,
) -> Result<HotkeyGuard, PlatformError> {
    x11_hotkeys::register(bindings, on_trigger)
}

#[cfg(not(target_os = "linux"))]
fn register_x11(
    _bindings: Vec<HotkeyBinding>,
    _on_trigger: HotkeyCallback,
) -> Result<HotkeyGuard, PlatformError> {
    Err(PlatformError::Unavailable(
        "X11 hotkeys are only supported on Linux".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_backend_reports_details_on_every_call() {
        let backend = LinuxBackend::from_selection(detect::select(&EnvSnapshot {
            wayland_display: Some("wayland-0".into()),
            desktop: Some("GNOME".into()),
            ..EnvSnapshot::default()
        }));
        let err = backend.list_windows().unwrap_err();
        match err {
            PlatformError::Unavailable(d) => {
                assert!(d.contains("GNOME"));
                assert!(d.contains("no standard protocol"));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(backend.display_area().is_err());
        assert!(backend.displays().is_err());
        assert!(backend.focused_window().is_err());
    }

    #[test]
    fn hotkey_hints_use_real_cli_syntax() {
        let hypr = EnvSnapshot {
            hyprland_signature: Some("sig".into()),
            ..EnvSnapshot::default()
        };
        match hotkey_selection(&hypr) {
            Err(PlatformError::Unavailable(m)) => {
                assert!(m.contains("bind = SUPER, H, exec, multibit tiling focus left"));
                assert!(m.contains("multibit tiling workspace 1"));
                assert!(m.contains("multibit call tiling.layout '{"));
            }
            other => panic!("unexpected {other:?}"),
        }
        let sway = EnvSnapshot {
            swaysock: Some("/x".into()),
            ..EnvSnapshot::default()
        };
        match hotkey_selection(&sway) {
            Err(PlatformError::Unavailable(m)) => {
                assert!(m.contains("bindsym Mod4+h exec multibit tiling focus left"));
            }
            other => panic!("unexpected {other:?}"),
        }
        let x = EnvSnapshot {
            display: Some(":0".into()),
            ..EnvSnapshot::default()
        };
        assert!(hotkey_selection(&x).is_ok());
        assert!(hotkey_selection(&EnvSnapshot::default()).is_err());
    }
}
