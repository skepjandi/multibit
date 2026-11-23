//! Per-user directories shared by every module, and the `config.toml` loader (see [`Config`]).
//!
//! | | config | data (state, downloads db, wallpaper library) |
//! |---|---|---|
//! | macOS | `~/Library/Application Support/openwindow` | same directory |
//! | Windows | `%APPDATA%\openwindow` | `%LOCALAPPDATA%\openwindow` |
//! | Linux | `$XDG_CONFIG_HOME` or `~/.config`, `/openwindow` | `$XDG_DATA_HOME` or `~/.local/share`, `/openwindow` |

mod settings;
pub use settings::{
    default_hotkeys, normalize_chord, Config, ConfigError, FloatRule, HotkeyAction, HotkeyEntry,
    TilingSettings,
};

use std::env;
use std::path::PathBuf;

const APP: &str = "openwindow";

fn home() -> PathBuf {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn var_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Directory for user-edited configuration files. Not created.
pub fn config_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support").join(APP)
    } else if cfg!(windows) {
        var_path("APPDATA")
            .unwrap_or_else(|| home().join("AppData/Roaming"))
            .join(APP)
    } else {
        var_path("XDG_CONFIG_HOME")
            .unwrap_or_else(|| home().join(".config"))
            .join(APP)
    }
}

/// Path of the user's `config.toml`. Not created.
pub fn config_file() -> PathBuf {
    config_dir().join("config.toml")
}

/// Directory for program-managed state. Not created.
pub fn data_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support").join(APP)
    } else if cfg!(windows) {
        var_path("LOCALAPPDATA")
            .unwrap_or_else(|| home().join("AppData/Local"))
            .join(APP)
    } else {
        var_path("XDG_DATA_HOME")
            .unwrap_or_else(|| home().join(".local/share"))
            .join(APP)
    }
}

/// The user's default downloads folder (`~/Downloads`). Not created.
pub fn default_downloads_dir() -> PathBuf {
    home().join("Downloads")
}

/// The user's pictures folder (`~/Pictures`), parent of the default wallpaper library.
pub fn pictures_dir() -> PathBuf {
    home().join("Pictures")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directories_end_in_the_app_name() {
        assert!(config_dir().ends_with(APP));
        assert!(data_dir().ends_with(APP));
    }
}
