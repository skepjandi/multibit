//! `settings.json` persistence: atomic, owner-only, corrupt files kept aside.

use crate::model::Settings;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("cannot write mouse settings to {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot serialize mouse settings: {0}")]
    Serialize(#[from] serde_json::Error),
}

/// `settings.json` in one directory. Replaced atomically and created owner-only.
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    /// Missing file: defaults. Unreadable, corrupt or invalid file: defaults, and the file is
    /// moved aside to `settings.json.corrupt` (never silently overwritten) with a note.
    pub fn load(&self) -> (Settings, Option<String>) {
        let path = self.file();
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Settings::default(), None)
            }
            Err(e) => {
                return (
                    Settings::default(),
                    Some(format!("cannot read {}: {e}", path.display())),
                )
            }
        };
        let parsed = serde_json::from_slice::<Settings>(&bytes)
            .map_err(|e| e.to_string())
            .and_then(|s| s.validate().map(|()| s));
        match parsed {
            Ok(settings) => (settings, None),
            Err(reason) => {
                let aside = path.with_extension("json.corrupt");
                let _ = fs::rename(&path, &aside);
                (
                    Settings::default(),
                    Some(format!(
                        "settings file was invalid ({reason}); kept as {}",
                        aside.display()
                    )),
                )
            }
        }
    }

    pub fn save(&self, settings: &Settings) -> Result<(), StoreError> {
        let path = self.file();
        let write = |source| StoreError::Write {
            path: path.clone(),
            source,
        };
        fs::create_dir_all(&self.dir).map_err(write)?;
        let tmp = path.with_extension("json.tmp");
        write_private(&tmp, &serde_json::to_vec_pretty(settings)?).map_err(write)?;
        fs::rename(&tmp, &path).map_err(write)
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        (dir, store)
    }

    #[test]
    fn missing_file_gives_defaults() {
        let (_dir, store) = store();
        assert_eq!(store.load(), (Settings::default(), None));
    }

    #[test]
    fn round_trips() {
        let (_dir, store) = store();
        let mut s = Settings {
            enabled: true,
            ..Settings::default()
        };
        s.scroll.reverse_direction = true;
        store.save(&s).unwrap();
        assert_eq!(store.load(), (s, None));
    }

    #[test]
    fn corrupt_file_is_kept_aside_and_reported() {
        let (dir, store) = store();
        fs::write(dir.path().join("settings.json"), b"{not json").unwrap();
        let (loaded, note) = store.load();
        assert_eq!(loaded, Settings::default());
        assert!(note.unwrap().contains("invalid"));
        assert!(dir.path().join("settings.json.corrupt").exists());
        assert!(!dir.path().join("settings.json").exists());
    }

    #[test]
    fn invalid_settings_are_kept_aside_too() {
        let (dir, store) = store();
        fs::write(
            dir.path().join("settings.json"),
            br#"{"pointer":{"speed":99}}"#,
        )
        .unwrap();
        let (loaded, note) = store.load();
        assert_eq!(loaded, Settings::default());
        assert!(note.unwrap().contains("pointer.speed"));
        assert!(dir.path().join("settings.json.corrupt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn settings_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, store) = store();
        store.save(&Settings::default()).unwrap();
        let mode = fs::metadata(dir.path().join("settings.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
    }
}
