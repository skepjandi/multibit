//! Disk cleanup, project-artifact purge, installer sweep and disk analysis.
//!
//! The model: `scan` finds removable [`Item`]s from a fixed rule table (never from client-supplied
//! paths), and `run` deletes only items whose id appears in a *fresh* scan. A client can therefore
//! never make the daemon delete an arbitrary path; the worst it can do is name an item that the
//! rules already consider disposable. Everything runs as the current user: no privileged targets
//! (system logs, Windows Update, package-manager caches) are touched.

mod analyze;
mod remove;
mod rules;
mod walk;

pub use analyze::{analyze, Analysis, Entry, LargeFile};
pub use rules::{Group, Locations, Os};

use remove::Tally;
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, thiserror::Error)]
pub enum CleanError {
    #[error("cannot determine the home directory (set HOME, or USERPROFILE on Windows)")]
    NoHome,
    #[error("not a directory: {0}")]
    NotADirectory(PathBuf),
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// How a target's removable bytes are located.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Delete what is inside `path`, keep `path` itself (cache directories).
    Contents,
    /// Delete `path` itself (a `node_modules`, an installer file).
    Whole,
}

/// One removable thing found by a scan.
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    /// Stable across scans while the thing exists: rule id, or `kind:path` for discovered items.
    pub id: String,
    pub group: Group,
    pub label: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
    #[serde(skip)]
    pub(crate) mode: Mode,
    #[serde(skip)]
    pub(crate) exclude: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Options {
    /// Groups to scan; empty means all.
    pub groups: Vec<Group>,
    /// Directories searched for project artifacts; empty means the usual code folders under home.
    pub roots: Vec<PathBuf>,
    /// Project artifacts modified more recently than this are left alone.
    pub min_age_days: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            roots: Vec::new(),
            min_age_days: 7,
        }
    }
}

impl Options {
    fn wants(&self, group: Group) -> bool {
        self.groups.is_empty() || self.groups.contains(&group)
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ItemResult {
    pub id: String,
    /// Bytes removed (dry run: bytes that would be).
    pub bytes: u64,
    /// Entries that could not be removed (in use, permission denied).
    pub failures: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Report {
    pub dry_run: bool,
    pub freed_bytes: u64,
    pub items: Vec<ItemResult>,
    /// Requested ids that no longer exist in a fresh scan; nothing was done for them.
    pub unknown: Vec<String>,
}

pub fn scan(options: &Options) -> Result<Vec<Item>, CleanError> {
    Ok(scan_in(&Locations::from_env()?, options))
}

/// Delete (or with `dry_run`, only total) the items named by `ids`. `log` receives one summary
/// line per item: `unix_seconds<TAB>id<TAB>bytes<TAB>failures`.
pub fn run(
    options: &Options,
    ids: &[String],
    dry_run: bool,
    log: Option<&Path>,
) -> Result<Report, CleanError> {
    Ok(run_in(&Locations::from_env()?, options, ids, dry_run, log))
}

pub(crate) fn scan_in(loc: &Locations, options: &Options) -> Vec<Item> {
    let mut items = Vec::new();
    for target in rules::targets(loc) {
        if !options.wants(target.group) {
            continue;
        }
        if let Some(item) = target.measure() {
            items.push(item);
        }
    }
    if options.wants(Group::Installer) {
        items.extend(rules::installers(loc));
    }
    if options.wants(Group::Project) {
        items.extend(rules::projects(loc, options));
    }
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.id.cmp(&b.id)));
    items
}

pub(crate) fn run_in(
    loc: &Locations,
    options: &Options,
    ids: &[String],
    dry_run: bool,
    log: Option<&Path>,
) -> Report {
    // Scan every group so any id a client saw earlier can still be resolved.
    let all = Options {
        groups: Vec::new(),
        ..options.clone()
    };
    let items = scan_in(loc, &all);
    let mut report = Report {
        dry_run,
        freed_bytes: 0,
        items: Vec::new(),
        unknown: Vec::new(),
    };
    for id in ids {
        let Some(item) = items.iter().find(|i| &i.id == id) else {
            report.unknown.push(id.clone());
            continue;
        };
        let result = if dry_run {
            ItemResult {
                id: id.clone(),
                bytes: item.bytes,
                failures: 0,
            }
        } else {
            let tally = remove::remove_item(item);
            record(log, id, &tally);
            ItemResult {
                id: id.clone(),
                bytes: tally.bytes,
                failures: tally.failures,
            }
        };
        report.freed_bytes += result.bytes;
        report.items.push(result);
    }
    report
}

fn record(log: Option<&Path>, id: &str, tally: &Tally) {
    let Some(path) = log else { return };
    if let Some(dir) = path.parent() {
        // The log is best-effort: failing to write it must not undo or hide a completed clean.
        let _ = std::fs::create_dir_all(dir);
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{secs}\t{id}\t{}\t{}", tally.bytes, tally.failures);
    }
}

#[cfg(test)]
mod tests;
