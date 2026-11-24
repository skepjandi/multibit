//! Read-only disk usage breakdown of one directory.

use crate::walk::disk_size;
use crate::CleanError;
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::{Path, PathBuf};

/// Entries visited before the walk stops and reports `truncated` (bounds a scan of `/`).
const MAX_VISITED: u64 = 3_000_000;
const LARGEST_FILES: usize = 20;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LargeFile {
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub path: PathBuf,
    pub total_bytes: u64,
    pub files: u64,
    /// The walk hit its entry limit; sizes are lower bounds.
    pub truncated: bool,
    /// Direct children, largest first, at most `limit`.
    pub entries: Vec<Entry>,
    pub largest_files: Vec<LargeFile>,
}

/// Sizes the direct children of `path`. `path` itself may be a symlink to a directory (`/tmp`
/// on macOS); symlinks below it are not followed. Unreadable subtrees count
/// as zero rather than failing the whole analysis.
pub fn analyze(path: &Path, limit: usize) -> Result<Analysis, CleanError> {
    let meta = std::fs::metadata(path).map_err(|source| CleanError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !meta.is_dir() {
        return Err(CleanError::NotADirectory(path.to_path_buf()));
    }
    let children = std::fs::read_dir(path).map_err(|source| CleanError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    let mut visited = 0u64;
    let mut files = 0u64;
    let mut entries = Vec::new();
    let mut heap: BinaryHeap<Reverse<(u64, PathBuf)>> = BinaryHeap::new();
    for child in children.flatten() {
        if visited > MAX_VISITED {
            break;
        }
        let child_path = child.path();
        let Ok(child_meta) = std::fs::symlink_metadata(&child_path) else {
            continue;
        };
        let is_dir = child_meta.is_dir();
        let mut bytes = 0;
        let mut stack = vec![(child_path.clone(), child_meta)];
        while let Some((current, meta)) = stack.pop() {
            visited += 1;
            if visited > MAX_VISITED {
                break;
            }
            if meta.is_dir() {
                let Ok(read) = std::fs::read_dir(&current) else {
                    continue;
                };
                for entry in read.flatten() {
                    if let Ok(m) = std::fs::symlink_metadata(entry.path()) {
                        stack.push((entry.path(), m));
                    }
                }
                continue;
            }
            let size = disk_size(&meta);
            bytes += size;
            files += 1;
            heap.push(Reverse((size, current)));
            if heap.len() > LARGEST_FILES {
                heap.pop();
            }
        }
        entries.push(Entry {
            name: child.file_name().to_string_lossy().into_owned(),
            path: child_path,
            bytes,
            is_dir,
        });
    }
    let total_bytes = entries.iter().map(|e| e.bytes).sum();
    entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    entries.truncate(limit);
    let mut largest: Vec<LargeFile> = heap
        .into_iter()
        .map(|Reverse((bytes, path))| LargeFile { path, bytes })
        .collect();
    largest.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    Ok(Analysis {
        path: path.to_path_buf(),
        total_bytes,
        files,
        truncated: visited > MAX_VISITED,
        entries,
        largest_files: largest,
    })
}
