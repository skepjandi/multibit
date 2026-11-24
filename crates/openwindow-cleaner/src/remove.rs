//! Deletion that keeps going past entries it cannot remove and never follows symlinks.

use crate::{Item, Mode};
use std::path::Path;

#[derive(Debug, Default)]
pub(crate) struct Tally {
    pub bytes: u64,
    pub failures: u64,
}

pub(crate) fn remove_item(item: &Item) -> Tally {
    let mut tally = Tally::default();
    match item.mode {
        Mode::Whole => remove_tree(&item.path, &mut tally),
        Mode::Contents => {
            if let Ok(entries) = std::fs::read_dir(&item.path) {
                for entry in entries.flatten() {
                    let child = entry.path();
                    if item.exclude.iter().any(|ex| ex.starts_with(&child)) {
                        continue;
                    }
                    remove_tree(&child, &mut tally);
                }
            }
        }
    }
    tally
}

fn remove_tree(path: &Path, tally: &mut Tally) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() {
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                remove_tree(&entry.path(), tally);
            }
        }
        if std::fs::remove_dir(path).is_err() {
            tally.failures += 1;
        }
        return;
    }
    let size = crate::walk::disk_size(&meta);
    if remove_file(path) {
        tally.bytes += size;
    } else {
        tally.failures += 1;
    }
}

fn remove_file(path: &Path) -> bool {
    if std::fs::remove_file(path).is_ok() {
        return true;
    }
    // Windows refuses to delete read-only files (common in caches); clear the flag and retry.
    #[cfg(windows)]
    {
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            let mut permissions = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            // Windows only: the flag is just FILE_ATTRIBUTE_READONLY, not unix mode bits.
            permissions.set_readonly(false);
            if std::fs::set_permissions(path, permissions).is_ok() {
                return std::fs::remove_file(path).is_ok();
            }
        }
    }
    false
}
