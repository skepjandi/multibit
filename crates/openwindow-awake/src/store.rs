//! `awake.json`: settings, triggers and the next trigger id. Sessions are deliberately not
//! persisted.

use crate::spec::{Settings, Trigger};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot serialize awake state: {0}")]
    Serialize(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Persisted {
    pub settings: Settings,
    pub triggers: Vec<Trigger>,
    pub next_id: u64,
}

impl Default for Persisted {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            triggers: Vec::new(),
            next_id: 1,
        }
    }
}

impl Persisted {
    fn validate(&self) -> Result<(), String> {
        self.settings.validate()?;
        for trigger in &self.triggers {
            if trigger.conditions.is_empty() {
                return Err(format!("trigger {} has no conditions", trigger.id));
            }
            for condition in &trigger.conditions {
                condition.validate()?;
            }
        }
        if self.triggers.iter().any(|t| t.id >= self.next_id) {
            return Err("next_id is not above every trigger id".into());
        }
        Ok(())
    }
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("awake.json")
    }

    /// Missing file: defaults. Unreadable, corrupt or invalid file: moved aside to
    /// `awake.json.corrupt` (never overwritten silently), defaults used, note returned.
    pub fn load(&self) -> (Persisted, Option<String>) {
        let path = self.file();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Persisted::default(), None)
            }
            Err(e) => {
                return (
                    Persisted::default(),
                    Some(format!("cannot read {}: {e}", path.display())),
                )
            }
        };
        let parsed = serde_json::from_slice::<Persisted>(&bytes)
            .map_err(|e| e.to_string())
            .and_then(|p| p.validate().map(|()| p));
        match parsed {
            Ok(persisted) => (persisted, None),
            Err(reason) => {
                let aside = path.with_extension("json.corrupt");
                let _ = fs::rename(&path, &aside);
                (
                    Persisted::default(),
                    Some(format!(
                        "awake.json was invalid ({reason}); kept as {}",
                        aside.display()
                    )),
                )
            }
        }
    }

    pub fn save(&self, persisted: &Persisted) -> Result<(), StoreError> {
        let path = self.file();
        let write = |source| StoreError::Write {
            path: path.clone(),
            source,
        };
        fs::create_dir_all(&self.dir).map_err(write)?;
        let tmp = path.with_extension("json.tmp");
        write_file(&tmp, &serde_json::to_vec_pretty(persisted)?).map_err(write)?;
        fs::rename(&tmp, &path).map_err(write)
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Condition, MatchMode};
    use serde_json::json;

    fn trigger() -> Trigger {
        Trigger {
            id: 3,
            name: "t".into(),
            enabled: true,
            match_mode: MatchMode::Any,
            conditions: vec![Condition::from_value(&json!({"type": "vpn"})).unwrap()],
            allow_display_sleep: Some(true),
        }
    }

    #[test]
    fn round_trips_settings_and_triggers() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        let mut persisted = Persisted::default();
        persisted.settings.clock_24h = false;
        persisted.triggers.push(trigger());
        persisted.next_id = 4;
        store.save(&persisted).unwrap();
        let (loaded, note) = store.load();
        assert_eq!(note, None);
        assert_eq!(loaded, persisted);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let (loaded, note) = Store::new(dir.path().to_path_buf()).load();
        assert_eq!((loaded, note), (Persisted::default(), None));
    }

    #[test]
    fn corrupt_or_invalid_files_are_kept_aside_and_reported() {
        for bad in [
            &b"{not json"[..],
            br#"{"settings": {"screensaver_after_mins": 0}}"#,
            br#"{"triggers": [{"id": 9, "name": "x", "conditions": []}], "next_id": 10}"#,
        ] {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("awake.json"), bad).unwrap();
            let (loaded, note) = Store::new(dir.path().to_path_buf()).load();
            assert_eq!(loaded, Persisted::default());
            assert!(note.unwrap().contains("invalid"));
            assert!(dir.path().join("awake.json.corrupt").exists());
        }
    }
}
