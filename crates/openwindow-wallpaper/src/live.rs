//! Supervision of the `openwindow-live` renderer processes.
//!
//! One child per target: a single display (`--display N`) or all displays (one process that
//! opens a window per screen). The pure parts (argument construction, restart policy,
//! stale-pid reaping) are driven through the [`Spawner`]/[`ChildProc`] traits so they are
//! tested with fakes.
//!
//! ## Cleaning up after a crashed daemon
//!
//! Two independent mechanisms keep a wallpaper from outliving its daemon:
//! 1. every child gets `--parent-pid <daemon pid>` and exits by itself within ~2 s when
//!    that process is gone (kill -9 of the daemon included);
//! 2. every live pid is recorded in `live-pids.json`; the next daemon start calls
//!    [`reap_stale`], which terminates recorded pids that still run `openwindow-live`
//!    (the name is re-checked so a recycled pid is never signalled).

use crate::media::{classify_source, MediaKind};
use crate::{Mode, WallpaperError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Exit codes of `openwindow-live` that must not be retried.
pub const EXIT_OK: i32 = 0;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_UNSUPPORTED: i32 = 3;

const BINARY: &str = if cfg!(windows) {
    "openwindow-live.exe"
} else {
    "openwindow-live"
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSpec {
    /// Absolute media path or `scene:<id>`.
    pub source: String,
    /// `None`: every display.
    pub display: Option<u64>,
    pub muted: bool,
    pub mode: Mode,
}

impl LiveSpec {
    pub fn args(&self, parent_pid: u32) -> Vec<String> {
        let mut args = vec![self.source.clone()];
        if let Some(d) = self.display {
            args.extend(["--display".into(), d.to_string()]);
        }
        if self.muted {
            args.push("--muted".into());
        }
        args.extend(["--mode".into(), self.mode.as_str().into()]);
        args.extend(["--parent-pid".into(), parent_pid.to_string()]);
        args
    }

    /// Validates the source/mode combination (scenes and videos cannot tile).
    pub fn validate(&self) -> Result<(), WallpaperError> {
        let kind = classify_source(&self.source).ok_or_else(|| {
            WallpaperError::InvalidArgument(format!(
                "`{}` is not a built-in scene, image, gif or video",
                self.source
            ))
        })?;
        if kind != MediaKind::Scene && !Path::new(&self.source).is_absolute() {
            return Err(WallpaperError::InvalidArgument(
                "live wallpaper path must be absolute".into(),
            ));
        }
        if kind != MediaKind::Scene && !Path::new(&self.source).is_file() {
            return Err(WallpaperError::NotFound(self.source.clone()));
        }
        if self.mode == Mode::Tile && matches!(kind, MediaKind::Video | MediaKind::Scene) {
            return Err(WallpaperError::Unsupported(
                "mode `tile` only applies to images and gifs".into(),
            ));
        }
        Ok(())
    }
}

/// A running child process.
pub trait ChildProc: Send {
    fn pid(&self) -> u32;
    /// `Some(code)` once exited (`-1` when killed by a signal).
    fn try_wait(&mut self) -> io::Result<Option<i32>>;
    /// Ask for a clean exit (SIGTERM; no-op request on Windows, where only `kill` exists).
    fn terminate(&mut self);
    fn kill(&mut self);
}

pub trait Spawner: Send + Sync {
    fn spawn(&self, spec: &LiveSpec) -> io::Result<Box<dyn ChildProc>>;
}

struct RealChild(Child);

impl ChildProc for RealChild {
    fn pid(&self) -> u32 {
        self.0.id()
    }
    fn try_wait(&mut self) -> io::Result<Option<i32>> {
        Ok(self.0.try_wait()?.map(|s| s.code().unwrap_or(-1)))
    }
    fn terminate(&mut self) {
        #[cfg(unix)]
        if let Ok(pid) = i32::try_from(self.0.id()) {
            // SAFETY: plain signal delivery to a child this struct owns.
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
        #[cfg(not(unix))]
        let _ = self.0.kill();
    }
    fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Finds `openwindow-live`: `OPENWINDOW_LIVE_BIN`, next to the running executable, then `PATH`.
pub fn locate_binary() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("OPENWINDOW_LIVE_BIN").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(BINARY)))
        .filter(|p| p.is_file());
    beside.or_else(|| {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|d| d.join(BINARY))
            .find(|p| p.is_file())
    })
}

pub struct ProcessSpawner;

impl Spawner for ProcessSpawner {
    fn spawn(&self, spec: &LiveSpec) -> io::Result<Box<dyn ChildProc>> {
        let bin = locate_binary().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "openwindow-live not found next to the daemon or in PATH \
                 (build it with `cmake -S live -B build-live && cmake --build build-live`)",
            )
        })?;
        let child = Command::new(bin)
            .args(spec.args(std::process::id()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?;
        Ok(Box::new(RealChild(child)))
    }
}

#[derive(Debug, Clone)]
pub struct Policy {
    pub max_restarts: u32,
    pub base_backoff: Duration,
    pub max_backoff: Duration,
    /// A child that stays up this long resets its restart counter.
    pub stable_after: Duration,
    /// `start` waits this long for an immediate exit to report its error.
    pub startup_grace: Duration,
    pub stop_timeout: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            max_restarts: 5,
            base_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
            stable_after: Duration::from_secs(30),
            startup_grace: Duration::from_millis(800),
            stop_timeout: Duration::from_secs(2),
        }
    }
}

impl Policy {
    pub fn backoff(&self, restarts: u32) -> Duration {
        self.base_backoff
            .checked_mul(1u32.checked_shl(restarts).unwrap_or(u32::MAX))
            .unwrap_or(self.max_backoff)
            .min(self.max_backoff)
    }
}

struct Entry {
    spec: LiveSpec,
    child: Option<Box<dyn ChildProc>>,
    started: Instant,
    restarts: u32,
    retry_at: Option<Instant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveItem {
    pub display: Option<u64>,
    pub path: String,
    pub pid: Option<u32>,
}

pub struct Supervisor {
    spawner: Box<dyn Spawner>,
    policy: Policy,
    pidfile: Option<PathBuf>,
    entries: Mutex<BTreeMap<Option<u64>, Entry>>,
    stopping: AtomicBool,
    /// Pids last written to the pid file, so the 250 ms monitor poll does no I/O when idle.
    written_pids: Mutex<Option<Vec<u32>>>,
    monitor: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Supervisor {
    pub fn new(spawner: Box<dyn Spawner>, policy: Policy, pidfile: Option<PathBuf>) -> Self {
        Self {
            spawner,
            policy,
            pidfile,
            entries: Mutex::new(BTreeMap::new()),
            stopping: AtomicBool::new(false),
            written_pids: Mutex::new(None),
            monitor: Mutex::new(None),
        }
    }

    /// Spawns the monitor thread that restarts crashed children (idempotent).
    pub fn start_monitor(self: &Arc<Self>) {
        let Ok(mut slot) = self.monitor.lock() else {
            return;
        };
        if slot.is_some() {
            return;
        }
        let weak = Arc::downgrade(self);
        *slot = std::thread::Builder::new()
            .name("wallpaper-live-monitor".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_millis(250));
                let Some(sup) = weak.upgrade() else { return };
                if sup.stopping.load(Ordering::Relaxed) {
                    return;
                }
                sup.poll(Instant::now());
            })
            .ok();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<Option<u64>, Entry>> {
        self.entries.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Starts `spec`, replacing conflicting entries (an all-displays entry conflicts with
    /// everything; a display entry with the same display or an all-displays entry).
    pub fn start(&self, spec: LiveSpec) -> Result<(), WallpaperError> {
        spec.validate()?;
        let mut entries = self.lock();
        let conflicts: Vec<Option<u64>> = entries
            .keys()
            .copied()
            .filter(|k| spec.display.is_none() || k.is_none() || *k == spec.display)
            .collect();
        let mut old: Vec<Entry> = conflicts.iter().filter_map(|k| entries.remove(k)).collect();
        self.stop_entries(&mut old);

        let mut child = self.spawner.spawn(&spec).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                WallpaperError::Unsupported(e.to_string())
            } else {
                WallpaperError::io("starting openwindow-live", e)
            }
        })?;
        let began = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(code)) => {
                    return Err(match code {
                        EXIT_UNSUPPORTED => WallpaperError::Unsupported(
                            "live wallpapers cannot run in this session (no desktop-level \
                             window placement available; see docs/wiki/wallpaper.md)"
                                .into(),
                        ),
                        EXIT_USAGE => WallpaperError::InvalidArgument(
                            "openwindow-live rejected the request (bad display index or \
                             unreadable media)"
                                .into(),
                        ),
                        _ => WallpaperError::Backend(format!(
                            "openwindow-live exited immediately with code {code}"
                        )),
                    });
                }
                Ok(None) => {}
                Err(e) => return Err(WallpaperError::io("watching openwindow-live", e)),
            }
            if began.elapsed() >= self.policy.startup_grace {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        entries.insert(
            spec.display,
            Entry {
                spec: spec.clone(),
                child: Some(child),
                started: Instant::now(),
                restarts: 0,
                retry_at: None,
            },
        );
        self.write_pidfile(&entries);
        Ok(())
    }

    /// Stops one display (`Some`) or everything (`None`).
    pub fn stop(&self, display: Option<u64>) -> Result<(), WallpaperError> {
        let mut entries = self.lock();
        let mut removed: Vec<Entry> = match display {
            None => std::mem::take(&mut *entries).into_values().collect(),
            Some(d) => match entries.remove(&Some(d)) {
                Some(e) => vec![e],
                None if entries.contains_key(&None) => {
                    return Err(WallpaperError::InvalidArgument(format!(
                        "display {d} is covered by an all-displays live wallpaper; \
                         stop it without `display`"
                    )))
                }
                None => Vec::new(),
            },
        };
        self.stop_entries(&mut removed);
        self.write_pidfile(&entries);
        Ok(())
    }

    fn stop_entries(&self, removed: &mut [Entry]) {
        for e in removed.iter_mut() {
            if let Some(c) = e.child.as_mut() {
                c.terminate();
            }
        }
        let deadline = Instant::now() + self.policy.stop_timeout;
        for e in removed.iter_mut() {
            let Some(c) = e.child.as_mut() else { continue };
            loop {
                if matches!(c.try_wait(), Ok(Some(_)) | Err(_)) {
                    break;
                }
                if Instant::now() >= deadline {
                    c.kill();
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    /// Stops every child and the monitor; called on daemon shutdown.
    pub fn shutdown(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.stop(None);
        let handle = self.monitor.lock().ok().and_then(|mut m| m.take());
        if let Some(h) = handle {
            if h.thread().id() != std::thread::current().id() {
                let _ = h.join();
            }
        }
    }

    pub fn items(&self) -> Vec<LiveItem> {
        self.lock()
            .values()
            .map(|e| LiveItem {
                display: e.spec.display,
                path: e.spec.source.clone(),
                pid: e.child.as_ref().map(|c| c.pid()),
            })
            .collect()
    }

    /// Reaps exited children: terminal exits are dropped, crashes are restarted with
    /// exponential backoff up to `max_restarts`.
    pub fn poll(&self, now: Instant) {
        let mut entries = self.lock();
        let mut dead = Vec::new();
        for (key, e) in entries.iter_mut() {
            if let Some(child) = e.child.as_mut() {
                match child.try_wait() {
                    Ok(None) => {
                        if e.restarts > 0
                            && now.duration_since(e.started) >= self.policy.stable_after
                        {
                            e.restarts = 0;
                        }
                        continue;
                    }
                    Ok(Some(code)) if matches!(code, EXIT_OK | EXIT_USAGE | EXIT_UNSUPPORTED) => {
                        eprintln!(
                            "openwindow-live ({:?}) exited with code {code}; not restarting",
                            e.spec.source_name()
                        );
                        dead.push(*key);
                        continue;
                    }
                    Ok(Some(code)) => {
                        eprintln!("openwindow-live exited with code {code}");
                    }
                    Err(err) => eprintln!("openwindow-live wait failed: {err}"),
                }
                if now.duration_since(e.started) >= self.policy.stable_after {
                    e.restarts = 0;
                }
                e.child = None;
                if e.restarts >= self.policy.max_restarts {
                    eprintln!("openwindow-live keeps crashing; giving up on display {key:?}");
                    dead.push(*key);
                    continue;
                }
                e.retry_at = Some(now + self.policy.backoff(e.restarts));
                e.restarts += 1;
            }
            if e.child.is_none() && e.retry_at.is_some_and(|t| now >= t) {
                match self.spawner.spawn(&e.spec) {
                    Ok(c) => {
                        e.child = Some(c);
                        e.started = now;
                        e.retry_at = None;
                    }
                    Err(err) => {
                        eprintln!("openwindow-live respawn failed: {err}");
                        if e.restarts >= self.policy.max_restarts {
                            dead.push(*key);
                        } else {
                            e.retry_at = Some(now + self.policy.backoff(e.restarts));
                            e.restarts += 1;
                        }
                    }
                }
            }
        }
        for k in &dead {
            entries.remove(k);
        }
        self.write_pidfile(&entries);
    }

    fn write_pidfile(&self, entries: &BTreeMap<Option<u64>, Entry>) {
        let Some(path) = &self.pidfile else { return };
        let pids: Vec<u32> = entries
            .values()
            .filter_map(|e| e.child.as_ref().map(|c| c.pid()))
            .collect();
        {
            let mut last = self.written_pids.lock().unwrap_or_else(|p| p.into_inner());
            if last.as_ref() == Some(&pids) {
                return;
            }
            *last = Some(pids.clone());
        }
        if pids.is_empty() {
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, json!({ "pids": pids }).to_string());
    }
}

impl LiveSpec {
    /// Source for logs: scene ids and file names only, never full paths.
    fn source_name(&self) -> String {
        Path::new(&self.source)
            .file_name()
            .map_or_else(|| self.source.clone(), |n| n.to_string_lossy().into_owned())
    }
}

#[derive(Serialize, Deserialize)]
struct PidFile {
    pids: Vec<u32>,
}

/// Terminates leftovers of a previous daemon recorded in `pidfile`. `is_live_process`
/// must say whether a pid currently runs `openwindow-live`; `terminate` signals it.
/// Returns the pids that were terminated. The file is removed afterwards.
pub fn reap_stale(
    pidfile: &Path,
    is_live_process: impl Fn(u32) -> bool,
    terminate: impl Fn(u32),
) -> Vec<u32> {
    let Ok(text) = std::fs::read_to_string(pidfile) else {
        return Vec::new();
    };
    let _ = std::fs::remove_file(pidfile);
    let Ok(file) = serde_json::from_str::<PidFile>(&text) else {
        return Vec::new();
    };
    file.pids
        .into_iter()
        .filter(|&pid| pid != std::process::id() && is_live_process(pid))
        .inspect(|&pid| terminate(pid))
        .collect()
}

/// [`reap_stale`] against the real process table.
pub fn reap_stale_processes(pidfile: &Path) -> Vec<u32> {
    use sysinfo::{Pid, ProcessesToUpdate, Signal, System};
    fn with_process<T>(pid: u32, f: impl FnOnce(&sysinfo::Process) -> T) -> Option<T> {
        let mut sys = System::new();
        let pid = Pid::from_u32(pid);
        sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
        sys.process(pid).map(f)
    }
    let is_live = |pid: u32| {
        with_process(pid, |p| {
            p.name().to_string_lossy().starts_with("openwindow-liv")
        })
        .unwrap_or(false)
    };
    let terminate = |pid: u32| {
        with_process(pid, |p| {
            if p.kill_with(Signal::Term).is_none() {
                p.kill();
            }
        });
    };
    reap_stale(pidfile, is_live, terminate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[derive(Default)]
    struct World {
        next_pid: AtomicU32,
        spawned: Mutex<Vec<(u32, LiveSpec)>>,
        /// pid -> exit code once "exited"
        exits: Mutex<BTreeMap<u32, i32>>,
        terminated: Mutex<Vec<u32>>,
        fail_spawn: AtomicBool,
        /// exit code every new child reports immediately
        instant_exit: Mutex<Option<i32>>,
    }

    struct FakeChild(u32, Arc<World>);
    impl ChildProc for FakeChild {
        fn pid(&self) -> u32 {
            self.0
        }
        fn try_wait(&mut self) -> io::Result<Option<i32>> {
            Ok(self.1.exits.lock().unwrap().get(&self.0).copied())
        }
        fn terminate(&mut self) {
            self.1.terminated.lock().unwrap().push(self.0);
            self.1.exits.lock().unwrap().insert(self.0, 0);
        }
        fn kill(&mut self) {
            self.1.exits.lock().unwrap().insert(self.0, -1);
        }
    }
    struct FakeSpawner(Arc<World>);
    impl Spawner for FakeSpawner {
        fn spawn(&self, spec: &LiveSpec) -> io::Result<Box<dyn ChildProc>> {
            if self.0.fail_spawn.load(Ordering::Relaxed) {
                return Err(io::Error::other("nope"));
            }
            let pid = 100 + self.0.next_pid.fetch_add(1, Ordering::Relaxed);
            self.0.spawned.lock().unwrap().push((pid, spec.clone()));
            if let Some(code) = *self.0.instant_exit.lock().unwrap() {
                self.0.exits.lock().unwrap().insert(pid, code);
            }
            Ok(Box::new(FakeChild(pid, Arc::clone(&self.0))))
        }
    }

    fn fast() -> Policy {
        Policy {
            startup_grace: Duration::ZERO,
            stop_timeout: Duration::from_millis(50),
            ..Policy::default()
        }
    }

    fn sup() -> (Supervisor, Arc<World>) {
        let w = Arc::new(World::default());
        (
            Supervisor::new(Box::new(FakeSpawner(Arc::clone(&w))), fast(), None),
            w,
        )
    }

    fn scene(display: Option<u64>) -> LiveSpec {
        LiveSpec {
            source: "scene:aurora".into(),
            display,
            muted: true,
            mode: Mode::Fill,
        }
    }

    #[test]
    fn argv_is_constructed_without_shell_strings() {
        let spec = LiveSpec {
            source: "/a b/c.mp4".into(),
            display: Some(1),
            muted: true,
            mode: Mode::Fit,
        };
        assert_eq!(
            spec.args(42),
            [
                "/a b/c.mp4",
                "--display",
                "1",
                "--muted",
                "--mode",
                "fit",
                "--parent-pid",
                "42"
            ]
        );
        let unmuted = LiveSpec {
            muted: false,
            display: None,
            ..spec
        };
        assert_eq!(unmuted.args(1)[1], "--mode");
    }

    #[test]
    fn validation() {
        assert!(scene(None).validate().is_ok());
        assert!(LiveSpec {
            source: "scene:nope".into(),
            ..scene(None)
        }
        .validate()
        .is_err());
        assert!(LiveSpec {
            source: "rel.mp4".into(),
            ..scene(None)
        }
        .validate()
        .is_err());
        assert!(LiveSpec {
            source: "/definitely/missing.mp4".into(),
            ..scene(None)
        }
        .validate()
        .is_err());
        assert!(LiveSpec {
            mode: Mode::Tile,
            ..scene(None)
        }
        .validate()
        .is_err());
    }

    #[test]
    fn backoff_doubles_up_to_the_cap() {
        let p = Policy::default();
        assert_eq!(p.backoff(0), Duration::from_secs(1));
        assert_eq!(p.backoff(3), Duration::from_secs(8));
        assert_eq!(p.backoff(10), Duration::from_secs(30));
        assert_eq!(p.backoff(40), Duration::from_secs(30));
    }

    #[test]
    fn start_status_and_stop() {
        let (s, w) = sup();
        s.start(scene(Some(0))).unwrap();
        s.start(scene(Some(1))).unwrap();
        let items = s.items();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].pid, Some(100));
        s.stop(Some(0)).unwrap();
        assert_eq!(s.items().len(), 1);
        assert_eq!(*w.terminated.lock().unwrap(), [100]);
        s.stop(None).unwrap();
        assert!(s.items().is_empty());
        assert_eq!(w.terminated.lock().unwrap().len(), 2);
    }

    #[test]
    fn all_displays_replaces_everything_and_per_display_replaces_all() {
        let (s, _w) = sup();
        s.start(scene(Some(0))).unwrap();
        s.start(scene(Some(1))).unwrap();
        s.start(scene(None)).unwrap();
        assert_eq!(s.items().len(), 1);
        assert_eq!(s.items()[0].display, None);
        assert!(
            s.stop(Some(1)).is_err(),
            "covered by the all-displays entry"
        );
        s.start(scene(Some(1))).unwrap();
        assert_eq!(s.items().len(), 1);
        assert_eq!(s.items()[0].display, Some(1));
    }

    #[test]
    fn immediate_unsupported_exit_is_a_typed_error() {
        let (s, w) = sup();
        *w.instant_exit.lock().unwrap() = Some(EXIT_UNSUPPORTED);
        assert!(matches!(
            s.start(scene(None)),
            Err(WallpaperError::Unsupported(_))
        ));
        *w.instant_exit.lock().unwrap() = Some(EXIT_USAGE);
        assert!(matches!(
            s.start(scene(None)),
            Err(WallpaperError::InvalidArgument(_))
        ));
        assert!(s.items().is_empty());
    }

    #[test]
    fn crashes_restart_with_backoff_then_give_up() {
        let (s, w) = sup();
        s.start(scene(Some(0))).unwrap();
        let t0 = Instant::now();
        let mut now = t0;
        let mut spawns_seen = 1;
        for attempt in 0..5u32 {
            let pid = w.spawned.lock().unwrap().last().unwrap().0;
            w.exits.lock().unwrap().insert(pid, 139);
            s.poll(now);
            assert_eq!(s.items()[0].pid, None, "waiting for the backoff");
            s.poll(now + s.policy.backoff(attempt) - Duration::from_millis(1));
            assert_eq!(w.spawned.lock().unwrap().len(), spawns_seen, "too early");
            now += s.policy.backoff(attempt);
            s.poll(now);
            spawns_seen += 1;
            assert_eq!(w.spawned.lock().unwrap().len(), spawns_seen);
            assert!(s.items()[0].pid.is_some());
        }
        let pid = w.spawned.lock().unwrap().last().unwrap().0;
        w.exits.lock().unwrap().insert(pid, 139);
        s.poll(now);
        assert!(s.items().is_empty(), "gave up after max_restarts");
    }

    #[test]
    fn stable_children_reset_the_counter_and_clean_exits_are_not_restarted() {
        let (s, w) = sup();
        s.start(scene(Some(0))).unwrap();
        let t0 = Instant::now();
        w.exits.lock().unwrap().insert(100, 139);
        s.poll(t0);
        s.poll(t0 + Duration::from_secs(1));
        assert_eq!(s.lock()[&Some(0)].restarts, 1);
        s.poll(t0 + Duration::from_secs(40));
        assert_eq!(s.lock()[&Some(0)].restarts, 0);
        let pid = w.spawned.lock().unwrap().last().unwrap().0;
        w.exits.lock().unwrap().insert(pid, 0);
        s.poll(t0 + Duration::from_secs(41));
        assert!(s.items().is_empty());
    }

    #[test]
    fn failed_respawns_eventually_drop_the_entry() {
        let (s, w) = sup();
        s.start(scene(Some(0))).unwrap();
        w.exits.lock().unwrap().insert(100, 1);
        w.fail_spawn.store(true, Ordering::Relaxed);
        let mut now = Instant::now();
        for _ in 0..40 {
            now += Duration::from_secs(31);
            s.poll(now);
        }
        assert!(s.items().is_empty());
    }

    #[test]
    fn pidfile_tracks_children_and_is_removed_when_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub/live-pids.json");
        let w = Arc::new(World::default());
        let s = Supervisor::new(
            Box::new(FakeSpawner(Arc::clone(&w))),
            fast(),
            Some(file.clone()),
        );
        s.start(scene(Some(0))).unwrap();
        s.start(scene(Some(1))).unwrap();
        let pf: PidFile = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(pf.pids, [100, 101]);
        s.shutdown();
        assert!(!file.exists());
    }

    #[test]
    fn reap_stale_only_terminates_live_openwindow_processes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("live-pids.json");
        std::fs::write(&file, r#"{"pids":[10,11,12]}"#).unwrap();
        let killed = Mutex::new(Vec::new());
        let reaped = reap_stale(
            &file,
            |pid| pid != 11,
            |pid| killed.lock().unwrap().push(pid),
        );
        assert_eq!(reaped, [10, 12]);
        assert_eq!(*killed.lock().unwrap(), [10, 12]);
        assert!(!file.exists());
        assert!(reap_stale(&file, |_| true, |_| panic!("no file")).is_empty());
        std::fs::write(&file, "garbage").unwrap();
        assert!(reap_stale(&file, |_| true, |_| panic!("bad file")).is_empty());
    }

    #[test]
    fn missing_binary_is_reported_as_unsupported() {
        struct Missing;
        impl Spawner for Missing {
            fn spawn(&self, _: &LiveSpec) -> io::Result<Box<dyn ChildProc>> {
                Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "openwindow-live not found",
                ))
            }
        }
        let s = Supervisor::new(Box::new(Missing), fast(), None);
        assert!(matches!(
            s.start(scene(None)),
            Err(WallpaperError::Unsupported(_))
        ));
    }
}
