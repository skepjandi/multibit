//! Wallpaper rotation: the pure scheduling core ([`Rotation`]) and the background thread
//! that drives it ([`RotationHandle`]).

use crate::media::{classify_path, MediaKind};
use crate::WallpaperError;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Applies one wallpaper (static or live). Implemented by the service, faked in tests.
pub trait Applier: Send + Sync {
    fn apply(&self, path: &Path, live: bool) -> Result<(), String>;
}

#[derive(Debug, Clone)]
pub struct Selection {
    /// Directory scanned (non-recursively) on every rotation, so added files are picked up.
    pub dir: Option<PathBuf>,
    /// Explicit files, in order, in addition to `dir`.
    pub paths: Vec<PathBuf>,
    pub shuffle: bool,
    /// Rotate live wallpapers (images, gifs and videos) instead of static images.
    pub live: bool,
}

fn eligible(path: &Path, live: bool) -> bool {
    match classify_path(path) {
        Some(MediaKind::Image) => true,
        Some(MediaKind::Gif | MediaKind::Video) => live,
        _ => false,
    }
}

impl Selection {
    pub fn candidates(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        if let Some(dir) = &self.dir {
            let mut found: Vec<PathBuf> = fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.metadata().is_ok_and(|m| m.is_file()))
                .map(|e| e.path())
                .filter(|p| eligible(p, self.live))
                .collect();
            found.sort();
            out.extend(found);
        }
        for p in &self.paths {
            if eligible(p, self.live) && p.is_file() && !out.contains(p) {
                out.push(p.clone());
            }
        }
        out
    }
}

/// Scheduling state. Time is a plain `Duration` since an arbitrary origin so tests can drive it.
pub struct Rotation {
    selection: Selection,
    interval: Duration,
    next_due: Duration,
    current: Option<PathBuf>,
    bag: Vec<PathBuf>,
    rng: Box<dyn FnMut(usize) -> usize + Send>,
}

impl Rotation {
    /// Due immediately (the first tick applies the first wallpaper).
    pub fn new(
        selection: Selection,
        interval: Duration,
        rng: Box<dyn FnMut(usize) -> usize + Send>,
    ) -> Result<Self, WallpaperError> {
        if interval.is_zero() {
            return Err(WallpaperError::InvalidArgument(
                "interval_secs must be at least 1".into(),
            ));
        }
        let rotation = Self {
            selection,
            interval,
            next_due: Duration::ZERO,
            current: None,
            bag: Vec::new(),
            rng,
        };
        if rotation.selection.candidates().is_empty() {
            return Err(WallpaperError::InvalidArgument(
                "no wallpapers to rotate: the directory or list has no eligible files".into(),
            ));
        }
        Ok(rotation)
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn current(&self) -> Option<&Path> {
        self.current.as_deref()
    }

    pub fn next_due(&self) -> Duration {
        self.next_due
    }

    pub fn is_live(&self) -> bool {
        self.selection.live
    }

    fn pick(&mut self, candidates: &[PathBuf]) -> Option<PathBuf> {
        if candidates.is_empty() {
            return None;
        }
        let chosen = if self.selection.shuffle {
            self.bag.retain(|p| candidates.contains(p));
            if self.bag.is_empty() {
                self.bag = candidates.to_vec();
            }
            let mut i = (self.rng)(self.bag.len()) % self.bag.len();
            // A new cycle must not start with the wallpaper that just ended the last one.
            if self.bag.len() > 1 && Some(&self.bag[i]) == self.current.as_ref() {
                i = (i + 1) % self.bag.len();
            }
            self.bag.swap_remove(i)
        } else {
            let next = self
                .current
                .as_ref()
                .and_then(|c| candidates.iter().position(|p| p == c))
                .map_or(0, |i| (i + 1) % candidates.len());
            candidates[next].clone()
        };
        Some(chosen)
    }

    /// Applies the next wallpaper if one is due at `now`. `None` = not due. An apply failure
    /// is returned but still consumes the interval (the next try is one interval later).
    pub fn tick(
        &mut self,
        now: Duration,
        applier: &dyn Applier,
    ) -> Option<Result<PathBuf, String>> {
        if now < self.next_due {
            return None;
        }
        self.next_due = now + self.interval;
        let candidates = self.selection.candidates();
        let Some(path) = self.pick(&candidates) else {
            return Some(Err("no eligible wallpapers left".into()));
        };
        Some(match applier.apply(&path, self.selection.live) {
            Ok(()) => {
                self.current = Some(path.clone());
                Ok(path)
            }
            Err(e) => Err(format!("{}: {e}", path.display())),
        })
    }
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

struct State {
    stop: bool,
    current: Option<PathBuf>,
}

/// A running rotation thread. Dropping it stops and joins the thread.
pub struct RotationHandle {
    shared: Arc<Shared>,
    interval: Duration,
    join: Option<JoinHandle<()>>,
}

impl RotationHandle {
    /// Applies the first wallpaper synchronously (so errors surface to the caller), then
    /// rotates every interval on a background thread.
    pub fn start(
        mut rotation: Rotation,
        applier: Arc<dyn Applier>,
    ) -> Result<Self, WallpaperError> {
        let first = rotation
            .tick(Duration::ZERO, applier.as_ref())
            .unwrap_or_else(|| Err("not due".into()))
            .map_err(WallpaperError::Backend)?;
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                stop: false,
                current: Some(first),
            }),
            wake: Condvar::new(),
        });
        let interval = rotation.interval();
        let thread_shared = Arc::clone(&shared);
        let origin = Instant::now();
        let join = std::thread::Builder::new()
            .name("wallpaper-rotation".into())
            .spawn(move || run(rotation, applier, thread_shared, origin))
            .map_err(|e| WallpaperError::io("starting rotation thread", e))?;
        Ok(Self {
            shared,
            interval,
            join: Some(join),
        })
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn current(&self) -> Option<PathBuf> {
        self.shared.state.lock().ok()?.current.clone()
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.stop = true;
        }
        self.shared.wake.notify_all();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for RotationHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run(mut rotation: Rotation, applier: Arc<dyn Applier>, shared: Arc<Shared>, origin: Instant) {
    let Ok(mut state) = shared.state.lock() else {
        return;
    };
    loop {
        if state.stop {
            return;
        }
        let now = origin.elapsed();
        if now >= rotation.next_due() {
            // Never hold the lock while applying (live apply can take a second).
            drop(state);
            match rotation.tick(now, applier.as_ref()) {
                Some(Ok(path)) => {
                    if let Ok(mut s) = shared.state.lock() {
                        s.current = Some(path);
                    }
                }
                Some(Err(e)) => eprintln!("wallpaper rotation: {e}"),
                None => {}
            }
            state = match shared.state.lock() {
                Ok(s) => s,
                Err(_) => return,
            };
            continue;
        }
        let wait = rotation.next_due() - now;
        state = match shared.wake.wait_timeout(state, wait) {
            Ok((s, _)) => s,
            Err(_) => return,
        };
    }
}

pub fn random_source() -> Box<dyn FnMut(usize) -> usize + Send> {
    let mut rng = fastrand::Rng::new();
    Box::new(move |n| rng.usize(..n.max(1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    struct Recorder {
        applied: Mutex<Vec<(PathBuf, bool)>>,
        fail_on: Option<PathBuf>,
    }
    impl Recorder {
        fn new() -> Self {
            Self {
                applied: Mutex::new(Vec::new()),
                fail_on: None,
            }
        }
        fn names(&self) -> Vec<String> {
            self.applied
                .lock()
                .unwrap()
                .iter()
                .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        }
    }
    impl Applier for Recorder {
        fn apply(&self, path: &Path, live: bool) -> Result<(), String> {
            if self.fail_on.as_deref() == Some(path) {
                return Err("boom".into());
            }
            self.applied
                .lock()
                .unwrap()
                .push((path.to_path_buf(), live));
            Ok(())
        }
    }

    fn dir_with(files: &[&str]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for f in files {
            fs::write(d.path().join(f), b"x").unwrap();
        }
        d
    }

    fn selection(d: &tempfile::TempDir, shuffle: bool, live: bool) -> Selection {
        Selection {
            dir: Some(d.path().to_path_buf()),
            paths: vec![],
            shuffle,
            live,
        }
    }

    fn rotation(sel: Selection, secs: u64) -> Rotation {
        Rotation::new(sel, Duration::from_secs(secs), Box::new(|_| 0)).unwrap()
    }

    #[test]
    fn sequential_rotation_with_a_fake_clock() {
        let d = dir_with(&["b.png", "a.jpg", "c.png", "note.txt", "v.mp4"]);
        let mut r = rotation(selection(&d, false, false), 10);
        let rec = Recorder::new();
        let s = Duration::from_secs;
        assert!(r.tick(s(0), &rec).unwrap().is_ok());
        assert!(r.tick(s(9), &rec).is_none(), "not due before the interval");
        assert!(r.tick(s(10), &rec).unwrap().is_ok());
        assert!(r.tick(s(15), &rec).is_none());
        assert!(r.tick(s(20), &rec).unwrap().is_ok());
        assert!(r.tick(s(30), &rec).unwrap().is_ok());
        assert_eq!(rec.names(), ["a.jpg", "b.png", "c.png", "a.jpg"]);
        assert_eq!(r.next_due(), s(40));
    }

    #[test]
    fn live_rotation_includes_videos_and_flags_live() {
        let d = dir_with(&["a.png", "b.mp4", "c.gif", "d.txt"]);
        let mut r = rotation(selection(&d, false, true), 1);
        let rec = Recorder::new();
        for t in 0..3 {
            r.tick(Duration::from_secs(t), &rec).unwrap().unwrap();
        }
        assert_eq!(rec.names(), ["a.png", "b.mp4", "c.gif"]);
        assert!(rec.applied.lock().unwrap().iter().all(|(_, live)| *live));
    }

    #[test]
    fn shuffle_visits_everything_before_repeating() {
        let d = dir_with(&["a.png", "b.png", "c.png"]);
        let mut rng = fastrand::Rng::with_seed(7);
        let mut r = Rotation::new(
            selection(&d, true, false),
            Duration::from_secs(1),
            Box::new(move |n| rng.usize(..n)),
        )
        .unwrap();
        let rec = Recorder::new();
        for t in 0..6 {
            r.tick(Duration::from_secs(t), &rec).unwrap().unwrap();
        }
        let names = rec.names();
        for window in names.chunks(3) {
            let mut w = window.to_vec();
            w.sort();
            assert_eq!(w, ["a.png", "b.png", "c.png"]);
        }
        assert!(
            names.windows(2).all(|w| w[0] != w[1]),
            "no immediate repeat: {names:?}"
        );
    }

    #[test]
    fn new_files_are_picked_up_and_failures_consume_the_interval() {
        let d = dir_with(&["a.png"]);
        let mut r = rotation(selection(&d, false, false), 5);
        let mut rec = Recorder::new();
        r.tick(Duration::ZERO, &rec).unwrap().unwrap();
        fs::write(d.path().join("b.png"), b"x").unwrap();
        rec.fail_on = Some(d.path().join("b.png"));
        let err = r.tick(Duration::from_secs(5), &rec).unwrap().unwrap_err();
        assert!(err.contains("boom"));
        assert_eq!(r.next_due(), Duration::from_secs(10));
        assert_eq!(r.current().unwrap(), d.path().join("a.png"));
    }

    #[test]
    fn rejects_empty_selection_and_zero_interval() {
        let d = dir_with(&["x.txt"]);
        assert!(Rotation::new(
            selection(&d, false, false),
            Duration::from_secs(1),
            Box::new(|_| 0)
        )
        .is_err());
        let d = dir_with(&["a.png"]);
        assert!(
            Rotation::new(selection(&d, false, false), Duration::ZERO, Box::new(|_| 0)).is_err()
        );
    }

    #[test]
    fn explicit_paths_are_filtered_and_deduplicated() {
        let d = dir_with(&["a.png", "b.png"]);
        let sel = Selection {
            dir: Some(d.path().to_path_buf()),
            paths: vec![
                d.path().join("a.png"),
                d.path().join("missing.png"),
                d.path().join("z.txt"),
            ],
            shuffle: false,
            live: false,
        };
        assert_eq!(sel.candidates().len(), 2);
    }

    #[test]
    fn thread_rotates_and_stops_cleanly() {
        struct Chan(Mutex<mpsc::Sender<PathBuf>>);
        impl Applier for Chan {
            fn apply(&self, p: &Path, _: bool) -> Result<(), String> {
                self.0
                    .lock()
                    .unwrap()
                    .send(p.to_path_buf())
                    .map_err(|e| e.to_string())
            }
        }
        let d = dir_with(&["a.png", "b.png"]);
        let (tx, rx) = mpsc::channel();
        let mut r = Rotation::new(
            selection(&d, false, false),
            Duration::from_secs(1),
            Box::new(|_| 0),
        )
        .unwrap();
        // Shrink the interval below the public minimum to keep the test fast.
        r.interval = Duration::from_millis(20);
        let handle = RotationHandle::start(r, Arc::new(Chan(Mutex::new(tx)))).unwrap();
        let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let third = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first, d.path().join("a.png"));
        assert_eq!(second, d.path().join("b.png"));
        assert_eq!(third, d.path().join("a.png"));
        assert!(handle.current().is_some());
        handle.stop();
        // Stopped: the sender was dropped with the thread's applier, so the channel closes.
        while rx.recv_timeout(Duration::from_secs(2)).is_ok() {}
    }
}
