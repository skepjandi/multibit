//! Runtime selection of the Linux backend from the process environment. Pure: the
//! environment is passed in as a snapshot so every branch is unit-testable.

use std::path::PathBuf;

#[derive(Debug, Default, Clone)]
pub(super) struct EnvSnapshot {
    pub hyprland_signature: Option<String>,
    pub xdg_runtime_dir: Option<String>,
    pub swaysock: Option<String>,
    pub display: Option<String>,
    pub wayland_display: Option<String>,
    pub desktop: Option<String>,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

impl EnvSnapshot {
    pub fn from_process_env() -> Self {
        Self {
            hyprland_signature: var("HYPRLAND_INSTANCE_SIGNATURE"),
            xdg_runtime_dir: var("XDG_RUNTIME_DIR"),
            swaysock: var("SWAYSOCK"),
            display: var("DISPLAY"),
            wayland_display: var("WAYLAND_DISPLAY"),
            desktop: var("XDG_CURRENT_DESKTOP"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Selection {
    /// Candidate socket paths, most likely first (`$XDG_RUNTIME_DIR/hypr/..`, then the
    /// pre-0.40 `/tmp/hypr/..`).
    Hyprland {
        sockets: Vec<PathBuf>,
    },
    Sway {
        socket: PathBuf,
    },
    X11,
    Unavailable {
        details: String,
    },
}

pub(super) fn select(env: &EnvSnapshot) -> Selection {
    if let Some(signature) = &env.hyprland_signature {
        let mut sockets = Vec::new();
        if let Some(runtime) = &env.xdg_runtime_dir {
            sockets.push(
                PathBuf::from(runtime)
                    .join("hypr")
                    .join(signature)
                    .join(".socket.sock"),
            );
        }
        sockets.push(
            PathBuf::from("/tmp/hypr")
                .join(signature)
                .join(".socket.sock"),
        );
        return Selection::Hyprland { sockets };
    }
    if let Some(socket) = &env.swaysock {
        return Selection::Sway {
            socket: PathBuf::from(socket),
        };
    }
    if env.display.is_some() {
        return Selection::X11;
    }
    Selection::Unavailable {
        details: unavailable_details(env),
    }
}

fn unavailable_details(env: &EnvSnapshot) -> String {
    match &env.wayland_display {
        Some(wayland) => {
            let desktop = env.desktop.as_deref().unwrap_or("unknown desktop");
            format!(
                "no supported display server detected: Wayland session ({wayland}, {desktop}) without \
                 DISPLAY/XWayland. Only Hyprland and Sway expose an IPC for managing other clients' \
                 windows; GNOME and KDE Wayland offer no standard protocol for it"
            )
        }
        None => "no supported display server detected: none of HYPRLAND_INSTANCE_SIGNATURE, \
                 SWAYSOCK, DISPLAY or WAYLAND_DISPLAY is set (is the daemon running inside \
                 the graphical session?)"
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> EnvSnapshot {
        EnvSnapshot::default()
    }

    #[test]
    fn hyprland_wins_over_everything() {
        let e = EnvSnapshot {
            hyprland_signature: Some("abc_123".into()),
            xdg_runtime_dir: Some("/run/user/1000".into()),
            swaysock: Some("/run/user/1000/sway.sock".into()),
            display: Some(":0".into()),
            ..env()
        };
        match select(&e) {
            Selection::Hyprland { sockets } => {
                assert_eq!(
                    sockets[0],
                    PathBuf::from("/run/user/1000/hypr/abc_123/.socket.sock")
                );
                assert_eq!(sockets[1], PathBuf::from("/tmp/hypr/abc_123/.socket.sock"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn sway_before_x11() {
        let e = EnvSnapshot {
            swaysock: Some("/tmp/sway.sock".into()),
            display: Some(":0".into()),
            ..env()
        };
        assert_eq!(
            select(&e),
            Selection::Sway {
                socket: PathBuf::from("/tmp/sway.sock")
            }
        );
    }

    #[test]
    fn display_selects_x11_even_on_wayland_with_xwayland() {
        let e = EnvSnapshot {
            display: Some(":0".into()),
            wayland_display: Some("wayland-0".into()),
            desktop: Some("GNOME".into()),
            ..env()
        };
        assert_eq!(select(&e), Selection::X11);
    }

    #[test]
    fn gnome_wayland_without_xwayland_is_unavailable_with_reason() {
        let e = EnvSnapshot {
            wayland_display: Some("wayland-0".into()),
            desktop: Some("KDE".into()),
            ..env()
        };
        match select(&e) {
            Selection::Unavailable { details } => {
                assert!(details.starts_with("no supported display server detected:"));
                assert!(details.contains("KDE"));
                assert!(details.contains("no standard protocol"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn nothing_set_is_unavailable() {
        assert!(matches!(select(&env()), Selection::Unavailable { .. }));
    }
}
