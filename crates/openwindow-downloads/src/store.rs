//! Atomic JSON persistence: one file per download plus `settings.json`.

use crate::error::Result;
use crate::model::{Record, StoredSettings};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn open(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(root.join("records"))?;
        fs::create_dir_all(root.join("torrents"))?;
        restrict_permissions(&root);
        Ok(Self { root })
    }

    pub fn torrents_dir(&self) -> PathBuf {
        self.root.join("torrents")
    }

    pub fn dht_file(&self) -> PathBuf {
        self.root.join("dht.json")
    }

    fn record_path(&self, id: &str) -> PathBuf {
        self.root.join("records").join(format!("{id}.json"))
    }

    pub fn save(&self, record: &Record) -> Result<()> {
        write_atomic(
            &self.record_path(&record.id),
            &serde_json::to_vec_pretty(record)?,
        )
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        match fs::remove_file(self.record_path(id)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Every readable record; unreadable files are skipped (and reported in the second value).
    pub fn load_all(&self) -> Result<(Vec<Record>, Vec<String>)> {
        let mut records = Vec::new();
        let mut skipped = Vec::new();
        for entry in fs::read_dir(self.root.join("records"))? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            match fs::read(&path)
                .map_err(crate::error::Error::from)
                .and_then(|bytes| Ok(serde_json::from_slice::<Record>(&bytes)?))
            {
                Ok(record) => records.push(record),
                Err(e) => skipped.push(format!("{}: {e}", path.display())),
            }
        }
        Ok((records, skipped))
    }

    pub fn load_settings(&self) -> Option<StoredSettings> {
        serde_json::from_slice(&fs::read(self.root.join("settings.json")).ok()?).ok()
    }

    pub fn save_settings(&self, settings: &StoredSettings) -> Result<()> {
        write_atomic(
            &self.root.join("settings.json"),
            &serde_json::to_vec_pretty(settings)?,
        )
    }
}

/// Write to a sibling temp file, fsync, then rename over the target.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(unix)]
fn restrict_permissions(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    // Best effort: records can hold request headers.
    let _ = fs::set_permissions(root, fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn restrict_permissions(_root: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, State};
    use std::collections::BTreeMap;

    fn record(id: &str) -> Record {
        Record {
            id: id.into(),
            kind: Kind::Http,
            url: "https://example.com/a.bin".into(),
            dir: "/tmp".into(),
            filename: "a.bin".into(),
            user_filename: false,
            state: State::Paused,
            total: Some(10),
            downloaded: 4,
            error: None,
            created_at: 1,
            connections: 8,
            headers: BTreeMap::new(),
            http: None,
            torrent: None,
            files: None,
        }
    }

    #[test]
    fn records_round_trip_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().to_path_buf()).unwrap();
        store.save(&record("a")).unwrap();
        store.save(&record("b")).unwrap();
        let (mut all, skipped) = store.load_all().unwrap();
        all.sort_by(|x, y| x.id.cmp(&y.id));
        assert!(skipped.is_empty());
        assert_eq!(
            all.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert_eq!(store.load_all().unwrap().0.len(), 1);
    }

    #[test]
    fn corrupt_records_are_skipped_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().to_path_buf()).unwrap();
        store.save(&record("ok")).unwrap();
        fs::write(dir.path().join("records/bad.json"), b"{not json").unwrap();
        let (all, skipped) = store.load_all().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(skipped.len(), 1);
    }

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().to_path_buf()).unwrap();
        assert!(store.load_settings().is_none());
        store
            .save_settings(&StoredSettings {
                limit: Some(5),
                max_active: 2,
            })
            .unwrap();
        let loaded = store.load_settings().unwrap();
        assert_eq!((loaded.limit, loaded.max_active), (Some(5), 2));
    }
}
