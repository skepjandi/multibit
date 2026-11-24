//! Symlink-safe size accounting shared by scan and analysis.

use std::fs::Metadata;
use std::path::Path;

/// Bytes a file occupies on disk (allocated blocks on unix, length elsewhere).
pub(crate) fn disk_size(meta: &Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.blocks() * 512
    }
    #[cfg(not(unix))]
    {
        meta.len()
    }
}

/// Total size and file count under `path`. Symlinks are counted as the link, never followed, so
/// a link into another tree can neither inflate the total nor be traversed by a later delete.
pub(crate) fn tree_size(path: &Path) -> (u64, u64) {
    let mut bytes = 0;
    let mut files = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&dir) else {
            continue;
        };
        if !meta.is_dir() {
            bytes += disk_size(&meta);
            files += 1;
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            stack.push(entry.path());
        }
    }
    (bytes, files)
}
