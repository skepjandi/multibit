use crate::History;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("cannot write clipboard history to {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot serialize clipboard history: {0}")]
    Serialize(#[from] serde_json::Error),
}

/// `history.json` in one directory. Copied text can hold passwords and tokens, so the file is
/// created owner-only and replaced atomically.
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("history.json")
    }

    /// Missing file: empty history. Unreadable or corrupt file: it is moved aside to
    /// `history.json.corrupt` (never overwritten silently) and the note is returned.
    pub fn load(&self) -> (History, Option<String>) {
        let path = self.file();
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (History::default(), None)
            }
            Err(e) => {
                return (
                    History::default(),
                    Some(format!("cannot read {}: {e}", path.display())),
                )
            }
        };
        match serde_json::from_slice(&bytes) {
            Ok(history) => (history, None),
            Err(e) => {
                let aside = path.with_extension("json.corrupt");
                let _ = fs::rename(&path, &aside);
                (
                    History::default(),
                    Some(format!(
                        "history file was corrupt ({e}); kept as {}",
                        aside.display()
                    )),
                )
            }
        }
    }

    pub fn save(&self, history: &History) -> Result<(), StoreError> {
        let path = self.file();
        let write = |source| StoreError::Write {
            path: path.clone(),
            source,
        };
        fs::create_dir_all(&self.dir).map_err(write)?;
        let tmp = path.with_extension("json.tmp");
        write_private(&tmp, &serde_json::to_vec(history)?).map_err(write)?;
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

    #[test]
    fn round_trips_pins_and_settings() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        let mut h = History::default();
        let id = h.push("hello", 5).unwrap();
        h.set_pinned(id, true);
        h.set_max_items(7);
        h.paused = true;
        store.save(&h).unwrap();

        let (loaded, note) = store.load();
        assert_eq!(note, None);
        assert_eq!(loaded.max_items(), 7);
        assert!(loaded.paused);
        assert_eq!(loaded.get(id).map(|e| e.pinned), Some(true));
    }

    #[test]
    fn corrupt_file_is_kept_aside_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        fs::write(dir.path().join("history.json"), b"{not json").unwrap();
        let (loaded, note) = store.load();
        assert!(loaded.is_empty());
        assert!(note.unwrap().contains("corrupt"));
        assert!(dir.path().join("history.json.corrupt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn history_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        store.save(&History::default()).unwrap();
        let mode = fs::metadata(dir.path().join("history.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
    }
}
