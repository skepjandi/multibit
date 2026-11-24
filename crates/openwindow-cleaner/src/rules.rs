//! What counts as disposable on each OS. Only user-owned, rebuildable locations are listed.

use crate::walk::tree_size;
use crate::{CleanError, Item, Mode, Options};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Temp files, logs, thumbnails, crash dumps, trash.
    System,
    Browser,
    Developer,
    /// Rebuildable per-project directories (`node_modules`, `target`, ...).
    Project,
    /// Downloaded installers (`.dmg`, `.exe`, `.deb`, ...).
    Installer,
}

impl Group {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "system" => Self::System,
            "browser" => Self::Browser,
            "developer" => Self::Developer,
            "project" => Self::Project,
            "installer" => Self::Installer,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Macos,
    Windows,
    Linux,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// Where the current user's directories live. Injectable so rules are testable on any host.
#[derive(Debug, Clone)]
pub struct Locations {
    pub os: Os,
    pub home: PathBuf,
    /// Per-user cache root: `~/Library/Caches`, `$XDG_CACHE_HOME`, `%LOCALAPPDATA%`.
    pub cache: PathBuf,
    /// `$XDG_DATA_HOME` (Linux); equal to `local` elsewhere.
    pub data: PathBuf,
    /// `%LOCALAPPDATA%` (Windows); equal to `cache` elsewhere.
    pub local: PathBuf,
    pub temp: PathBuf,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl Locations {
    pub fn from_env() -> Result<Self, CleanError> {
        let os = Os::current();
        let home = env_path(if os == Os::Windows {
            "USERPROFILE"
        } else {
            "HOME"
        })
        .filter(|h| h.is_absolute())
        .ok_or(CleanError::NoHome)?;
        let (cache, data, local) = match os {
            Os::Macos => (
                home.join("Library/Caches"),
                home.join("Library/Application Support"),
                home.join("Library/Caches"),
            ),
            Os::Windows => {
                let local = env_path("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData/Local"));
                (local.clone(), local.clone(), local)
            }
            Os::Linux => (
                env_path("XDG_CACHE_HOME").unwrap_or_else(|| home.join(".cache")),
                env_path("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")),
                home.join(".cache"),
            ),
        };
        Ok(Self {
            os,
            temp: env_path("TEMP").unwrap_or_else(|| local.join("Temp")),
            home,
            cache,
            data,
            local,
        })
    }
}

pub(crate) struct Target {
    pub id: &'static str,
    pub group: Group,
    pub label: &'static str,
    pub root: PathBuf,
    /// Other targets nested inside `root`; they are reported on their own, not double counted.
    pub exclude: Vec<PathBuf>,
}

impl Target {
    /// `None` when the directory is missing, a symlink (deleting through it could leave the
    /// user's tree), or has nothing in it.
    pub fn measure(&self) -> Option<Item> {
        let meta = std::fs::symlink_metadata(&self.root).ok()?;
        if !meta.is_dir() {
            return None;
        }
        let (mut bytes, mut files) = (0, 0);
        for entry in std::fs::read_dir(&self.root).ok()?.flatten() {
            let child = entry.path();
            if self.exclude.iter().any(|ex| ex.starts_with(&child)) {
                continue;
            }
            let (b, f) = tree_size(&child);
            bytes += b;
            files += f;
        }
        (files > 0).then(|| Item {
            id: self.id.to_string(),
            group: self.group,
            label: self.label.to_string(),
            path: self.root.clone(),
            bytes,
            files,
            mode: Mode::Contents,
            exclude: self.exclude.clone(),
        })
    }
}

pub(crate) fn targets(loc: &Locations) -> Vec<Target> {
    let mut list = Vec::new();
    let mut add = |id, group, label, root: PathBuf| {
        list.push(Target {
            id,
            group,
            label,
            root,
            exclude: Vec::new(),
        })
    };
    let home = &loc.home;
    let cache = &loc.cache;
    use Group::{Browser, Developer, System};
    match loc.os {
        Os::Macos => {
            add("user-cache", System, "App caches", cache.clone());
            add("user-logs", System, "App logs", home.join("Library/Logs"));
            add("trash", System, "Trash", home.join(".Trash"));
            add(
                "chrome-cache",
                Browser,
                "Chrome cache",
                cache.join("Google/Chrome"),
            );
            add(
                "edge-cache",
                Browser,
                "Edge cache",
                cache.join("Microsoft Edge"),
            );
            add(
                "brave-cache",
                Browser,
                "Brave cache",
                cache.join("BraveSoftware"),
            );
            add(
                "firefox-cache",
                Browser,
                "Firefox cache",
                cache.join("Firefox"),
            );
            add("pip-cache", Developer, "pip cache", cache.join("pip"));
            add("yarn-cache", Developer, "Yarn cache", cache.join("Yarn"));
            add(
                "go-build-cache",
                Developer,
                "Go build cache",
                cache.join("go-build"),
            );
            add(
                "homebrew-cache",
                Developer,
                "Homebrew downloads",
                cache.join("Homebrew"),
            );
            add(
                "xcode-derived-data",
                Developer,
                "Xcode DerivedData",
                home.join("Library/Developer/Xcode/DerivedData"),
            );
        }
        Os::Linux => {
            add("user-cache", System, "App caches", cache.clone());
            add("thumbnails", System, "Thumbnails", cache.join("thumbnails"));
            add("trash", System, "Trash", loc.data.join("Trash"));
            add(
                "chrome-cache",
                Browser,
                "Chrome cache",
                cache.join("google-chrome"),
            );
            add(
                "chromium-cache",
                Browser,
                "Chromium cache",
                cache.join("chromium"),
            );
            add(
                "edge-cache",
                Browser,
                "Edge cache",
                cache.join("microsoft-edge"),
            );
            add(
                "brave-cache",
                Browser,
                "Brave cache",
                cache.join("BraveSoftware"),
            );
            add(
                "firefox-cache",
                Browser,
                "Firefox cache",
                cache.join("mozilla/firefox"),
            );
            add("pip-cache", Developer, "pip cache", cache.join("pip"));
            add("yarn-cache", Developer, "Yarn cache", cache.join("yarn"));
            add(
                "go-build-cache",
                Developer,
                "Go build cache",
                cache.join("go-build"),
            );
        }
        Os::Windows => {
            let local = &loc.local;
            add("temp", System, "Temporary files", loc.temp.clone());
            add(
                "crash-dumps",
                System,
                "Crash dumps",
                local.join("CrashDumps"),
            );
            add(
                "thumbnails",
                System,
                "Thumbnail and icon cache",
                local.join("Microsoft/Windows/Explorer"),
            );
            add(
                "inet-cache",
                System,
                "Internet cache",
                local.join("Microsoft/Windows/INetCache"),
            );
            add(
                "error-reports",
                System,
                "Error reports",
                local.join("Microsoft/Windows/WER"),
            );
            let chrome = "Google/Chrome/User Data/Default/Cache";
            add("chrome-cache", Browser, "Chrome cache", local.join(chrome));
            let edge = "Microsoft/Edge/User Data/Default/Cache";
            add("edge-cache", Browser, "Edge cache", local.join(edge));
            let brave = "BraveSoftware/Brave-Browser/User Data/Default/Cache";
            add("brave-cache", Browser, "Brave cache", local.join(brave));
            add("pip-cache", Developer, "pip cache", local.join("pip/Cache"));
            add(
                "yarn-cache",
                Developer,
                "Yarn cache",
                local.join("Yarn/Cache"),
            );
            add(
                "go-build-cache",
                Developer,
                "Go build cache",
                local.join("go-build"),
            );
        }
    }
    // Same on every OS (npm on Windows keeps it under %LOCALAPPDATA%).
    let npm = if loc.os == Os::Windows {
        loc.local.join("npm-cache/_cacache")
    } else {
        home.join(".npm/_cacache")
    };
    add("npm-cache", Developer, "npm cache", npm);
    add(
        "cargo-registry-cache",
        Developer,
        "Cargo downloaded crates",
        home.join(".cargo/registry/cache"),
    );
    add(
        "gradle-cache",
        Developer,
        "Gradle caches",
        home.join(".gradle/caches"),
    );

    let roots: Vec<PathBuf> = list.iter().map(|t| t.root.clone()).collect();
    for target in &mut list {
        target.exclude = roots
            .iter()
            .filter(|other| **other != target.root && other.starts_with(&target.root))
            .cloned()
            .collect();
    }
    list
}

const INSTALLER_EXTENSIONS: &[(Os, &[&str])] = &[
    (Os::Macos, &["dmg", "pkg"]),
    (Os::Windows, &["exe", "msi", "msix"]),
    (Os::Linux, &["deb", "rpm", "appimage"]),
];

/// Installer files directly inside `~/Downloads`.
pub(crate) fn installers(loc: &Locations) -> Vec<Item> {
    let Some((_, extensions)) = INSTALLER_EXTENSIONS.iter().find(|(os, _)| *os == loc.os) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(loc.home.join("Downloads")) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if !ext.is_some_and(|e| extensions.contains(&e.as_str())) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        items.push(Item {
            id: format!("installer:{}", path.display()),
            group: Group::Installer,
            label: name,
            bytes: crate::walk::disk_size(&meta),
            files: 1,
            path,
            mode: Mode::Whole,
            exclude: Vec::new(),
        });
    }
    items
}

/// A directory name that is rebuildable, with a file that proves it belongs to a project.
/// Markers are relative to the artifact's parent, so a stray `target` dir in a folder with no
/// `Cargo.toml` is never matched.
const ARTIFACTS: &[(&str, &[&str])] = &[
    ("node_modules", &["package.json"]),
    (".next", &["package.json"]),
    (".nuxt", &["package.json"]),
    ("target", &["Cargo.toml", "pom.xml"]),
    (
        ".gradle",
        &["build.gradle", "build.gradle.kts", "settings.gradle"],
    ),
    ("Pods", &["Podfile"]),
    (".build", &["Package.swift"]),
    (".venv", &[".venv/pyvenv.cfg"]),
    ("venv", &["venv/pyvenv.cfg"]),
];

const MAX_PROJECT_DEPTH: usize = 6;
const SKIP_DIRS: &[&str] = &["Library", "AppData", "Applications", "node_modules"];

fn default_project_roots(home: &Path) -> Vec<PathBuf> {
    [
        "Projects",
        "Developer",
        "dev",
        "code",
        "src",
        "repos",
        "workspace",
        "GitHub",
        "Documents/GitHub",
    ]
    .iter()
    .map(|d| home.join(d))
    .collect()
}

pub(crate) fn projects(loc: &Locations, options: &Options) -> Vec<Item> {
    let roots = if options.roots.is_empty() {
        default_project_roots(&loc.home)
    } else {
        options.roots.clone()
    };
    let cutoff = SystemTime::now().checked_sub(Duration::from_secs(
        options.min_age_days.saturating_mul(86_400),
    ));
    let mut items = Vec::new();
    for root in roots {
        let mut stack = vec![(root, 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if !file_type.is_dir() {
                    continue; // also skips symlinks
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = entry.path();
                if is_artifact(&dir, &name) {
                    if let Some(item) = artifact_item(&path, &name, cutoff) {
                        items.push(item);
                    }
                } else if depth < MAX_PROJECT_DEPTH
                    && !name.starts_with('.')
                    && !SKIP_DIRS.contains(&name.as_str())
                {
                    stack.push((path, depth + 1));
                }
            }
        }
    }
    items
}

fn is_artifact(parent: &Path, name: &str) -> bool {
    ARTIFACTS
        .iter()
        .find(|(n, _)| *n == name)
        .is_some_and(|(_, markers)| markers.iter().any(|m| parent.join(m).is_file()))
}

fn artifact_item(path: &Path, name: &str, cutoff: Option<SystemTime>) -> Option<Item> {
    let modified = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    if cutoff.is_some_and(|c| modified > c) {
        return None;
    }
    let (bytes, files) = tree_size(path);
    let project = path
        .parent()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(Item {
        id: format!("project:{}", path.display()),
        group: Group::Project,
        label: format!("{project}/{name}"),
        path: path.to_path_buf(),
        bytes,
        files,
        mode: Mode::Whole,
        exclude: Vec::new(),
    })
}
