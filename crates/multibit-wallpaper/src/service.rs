//! The `wallpaper.*` protocol surface: parameter parsing and dispatch onto the static
//! backend, the library, the rotation thread and the live supervisor.

use crate::backend::{self, DisplayWallpaper, StaticBackend};
use crate::library::Library;
use crate::live::{self, LiveSpec, Policy, ProcessSpawner, Supervisor};
use crate::media::{classify_path, classify_source, MediaKind, SCENES};
use crate::online;
use crate::rotation::{random_source, Applier, Rotation, RotationHandle, Selection};
use crate::{Mode, WallpaperError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Wallpapers last set through the daemon, used where the OS cannot report them.
#[derive(Debug, Default, serde::Serialize, Deserialize)]
struct Remembered {
    all: Option<String>,
    displays: BTreeMap<u64, String>,
}

struct Core {
    backend: Box<dyn StaticBackend>,
    supervisor: Arc<Supervisor>,
    state_file: Option<PathBuf>,
    remembered: Mutex<Remembered>,
}

impl Core {
    fn set_static(
        &self,
        path: &Path,
        display: Option<u64>,
        mode: Mode,
    ) -> Result<(), WallpaperError> {
        validate_static(path)?;
        self.backend.set(path, display, mode)?;
        let mut mem = self.remembered.lock().unwrap_or_else(|p| p.into_inner());
        let text = path.to_string_lossy().into_owned();
        match display {
            None => {
                mem.all = Some(text);
                mem.displays.clear();
            }
            Some(d) => {
                mem.displays.insert(d, text);
            }
        }
        if let Some(file) = &self.state_file {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(json) = serde_json::to_string(&*mem) {
                let _ = std::fs::write(file, json);
            }
        }
        Ok(())
    }
}

impl Applier for Core {
    fn apply(&self, path: &Path, live: bool) -> Result<(), String> {
        let result = if live {
            self.supervisor.start(LiveSpec {
                source: path.to_string_lossy().into_owned(),
                display: None,
                muted: true,
                mode: Mode::Fill,
            })
        } else {
            self.set_static(path, None, Mode::Fill)
        };
        result.map_err(|e| e.to_string())
    }
}

fn validate_static(path: &Path) -> Result<(), WallpaperError> {
    if !path.is_absolute() {
        return Err(WallpaperError::InvalidArgument(
            "path must be absolute".into(),
        ));
    }
    if !path.is_file() {
        return Err(WallpaperError::NotFound(path.display().to_string()));
    }
    match classify_path(path) {
        Some(MediaKind::Image) => Ok(()),
        Some(MediaKind::Gif | MediaKind::Video) => Err(WallpaperError::InvalidArgument(
            "animated and video wallpapers are live wallpapers; use wallpaper.live.start".into(),
        )),
        _ => Err(WallpaperError::InvalidArgument(format!(
            "{} is not a supported image",
            path.display()
        ))),
    }
}

pub struct WallpaperService {
    core: Arc<Core>,
    library: Library,
    rotation: Mutex<Option<RotationHandle>>,
}

#[derive(Deserialize)]
struct SetParams {
    path: String,
    display: Option<u64>,
    mode: Option<Mode>,
}

#[derive(Deserialize)]
struct PathParams {
    path: String,
}

#[derive(Deserialize)]
struct SearchParams {
    source: String,
    query: Option<String>,
    page: Option<u32>,
}

#[derive(Deserialize)]
struct UrlParams {
    url: String,
}

#[derive(Deserialize)]
struct LiveStartParams {
    path: String,
    display: Option<u64>,
    muted: Option<bool>,
    mode: Option<Mode>,
}

#[derive(Deserialize, Default)]
struct DisplayParams {
    display: Option<u64>,
}

#[derive(Deserialize)]
struct RotateParams {
    dir: Option<String>,
    paths: Option<Vec<String>>,
    interval_secs: u64,
    shuffle: Option<bool>,
    live: Option<bool>,
}

fn params<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, WallpaperError> {
    let value = if value.is_null() { &json!({}) } else { value };
    serde_json::from_value(value.clone())
        .map_err(|e| WallpaperError::InvalidArgument(format!("invalid parameters: {e}")))
}

impl WallpaperService {
    /// The real service: OS backend, `data_dir()/wallpapers`, `multibit-live` supervision.
    /// Reaps live renderers left behind by a crashed previous daemon.
    pub fn new() -> Self {
        let library = Library::new(Library::default_dir());
        let pidfile = library.dir().join("live-pids.json");
        live::reap_stale_processes(&pidfile);
        let state_file = multibit_config::data_dir().join("wallpaper-state.json");
        let supervisor = Arc::new(Supervisor::new(
            Box::new(ProcessSpawner),
            Policy::default(),
            Some(pidfile),
        ));
        supervisor.start_monitor();
        Self::with_parts(
            backend::default_backend(),
            library,
            supervisor,
            Some(state_file),
        )
    }

    pub fn with_parts(
        backend: Box<dyn StaticBackend>,
        library: Library,
        supervisor: Arc<Supervisor>,
        state_file: Option<PathBuf>,
    ) -> Self {
        let remembered = state_file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            core: Arc::new(Core {
                backend,
                supervisor,
                state_file,
                remembered: Mutex::new(remembered),
            }),
            library,
            rotation: Mutex::new(None),
        }
    }

    pub fn handle(&self, method: &str, p: &Value) -> Option<Result<Value, String>> {
        if !method.starts_with("wallpaper.") {
            return None;
        }
        let result = match method {
            "wallpaper.set" => self.set(p),
            "wallpaper.get" => self.get(),
            "wallpaper.library.list" => self.library_list(),
            "wallpaper.library.add" => self.library_add(p),
            "wallpaper.library.remove" => self.library_remove(p),
            "wallpaper.online.sources" => Ok(json!(online::SOURCES)),
            "wallpaper.online.search" => self.online_search(p),
            "wallpaper.online.download" => self.online_download(p),
            "wallpaper.live.start" => self.live_start(p),
            "wallpaper.live.stop" => self.live_stop(p),
            "wallpaper.live.status" => Ok(self.live_status()),
            "wallpaper.live.scenes" => Ok(json!(SCENES)),
            "wallpaper.rotate.start" => self.rotate_start(p),
            "wallpaper.rotate.stop" => self.rotate_stop(),
            "wallpaper.rotate.status" => Ok(self.rotate_status()),
            _ => return None,
        };
        Some(result.map_err(|e| e.to_string()))
    }

    pub fn shutdown(&self) {
        if let Some(handle) = self.rotation.lock().ok().and_then(|mut r| r.take()) {
            handle.stop();
        }
        self.core.supervisor.shutdown();
    }

    fn set(&self, p: &Value) -> Result<Value, WallpaperError> {
        let p: SetParams = params(p)?;
        self.core
            .set_static(Path::new(&p.path), p.display, p.mode.unwrap_or_default())?;
        Ok(Value::Null)
    }

    fn get(&self) -> Result<Value, WallpaperError> {
        let mut displays: Vec<DisplayWallpaper> = self.core.backend.get()?;
        let mem = self
            .core
            .remembered
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let out: Vec<Value> = displays
            .drain(..)
            .map(|d| {
                let path = d
                    .path
                    .map(|p| p.to_string_lossy().into_owned())
                    .or_else(|| mem.displays.get(&d.id).cloned())
                    .or_else(|| mem.all.clone());
                json!({ "id": d.id, "path": path })
            })
            .collect();
        Ok(json!({ "displays": out }))
    }

    fn library_list(&self) -> Result<Value, WallpaperError> {
        Ok(json!(self.library.list()?))
    }

    fn library_add(&self, p: &Value) -> Result<Value, WallpaperError> {
        let p: PathParams = params(p)?;
        Ok(json!(self.library.add(Path::new(&p.path))?))
    }

    fn library_remove(&self, p: &Value) -> Result<Value, WallpaperError> {
        let p: PathParams = params(p)?;
        self.library.remove(Path::new(&p.path))?;
        Ok(Value::Null)
    }

    fn online_search(&self, p: &Value) -> Result<Value, WallpaperError> {
        let p: SearchParams = params(p)?;
        Ok(json!(online::search(
            &p.source,
            p.query.as_deref(),
            p.page.unwrap_or(1)
        )?))
    }

    fn online_download(&self, p: &Value) -> Result<Value, WallpaperError> {
        let p: UrlParams = params(p)?;
        Ok(json!(online::download(&self.library, &p.url)?))
    }

    fn live_start(&self, p: &Value) -> Result<Value, WallpaperError> {
        let p: LiveStartParams = params(p)?;
        if classify_source(&p.path).is_none() {
            return Err(WallpaperError::InvalidArgument(format!(
                "`{}` is not a built-in scene (scene:aurora, scene:matrix, scene:waves), \
                 image, gif or video",
                p.path
            )));
        }
        self.core.supervisor.start(LiveSpec {
            source: p.path,
            display: p.display,
            muted: p.muted.unwrap_or(true),
            mode: p.mode.unwrap_or_default(),
        })?;
        Ok(self.live_status())
    }

    fn live_stop(&self, p: &Value) -> Result<Value, WallpaperError> {
        let p: DisplayParams = params(p)?;
        self.core.supervisor.stop(p.display)?;
        Ok(Value::Null)
    }

    fn live_status(&self) -> Value {
        let items = self.core.supervisor.items();
        json!({
            "running": !items.is_empty(),
            "items": items.iter().map(|i| json!({
                "display": i.display, "path": i.path, "pid": i.pid,
            })).collect::<Vec<_>>(),
        })
    }

    fn rotate_start(&self, p: &Value) -> Result<Value, WallpaperError> {
        let p: RotateParams = params(p)?;
        let paths: Vec<PathBuf> = p
            .paths
            .unwrap_or_default()
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let dir = match (&p.dir, paths.is_empty()) {
            (Some(d), _) => Some(PathBuf::from(d)),
            (None, true) => Some(self.library.dir().to_path_buf()),
            (None, false) => None,
        };
        let selection = Selection {
            dir,
            paths,
            shuffle: p.shuffle.unwrap_or(false),
            live: p.live.unwrap_or(false),
        };
        let rotation = Rotation::new(
            selection,
            Duration::from_secs(p.interval_secs),
            random_source(),
        )?;
        // Stop the previous rotation first so two threads never fight over the wallpaper.
        let mut slot = self.rotation.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(old) = slot.take() {
            old.stop();
        }
        let applier: Arc<dyn Applier> = Arc::clone(&self.core) as Arc<dyn Applier>;
        *slot = Some(RotationHandle::start(rotation, applier)?);
        drop(slot);
        Ok(self.rotate_status())
    }

    fn rotate_stop(&self) -> Result<Value, WallpaperError> {
        let old = self
            .rotation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(handle) = old {
            handle.stop();
        }
        Ok(Value::Null)
    }

    fn rotate_status(&self) -> Value {
        let slot = self.rotation.lock().unwrap_or_else(|p| p.into_inner());
        match slot.as_ref() {
            Some(h) => json!({
                "running": true,
                "interval_secs": h.interval().as_secs(),
                "current": h.current().map(|p| p.to_string_lossy().into_owned()),
            }),
            None => json!({ "running": false, "interval_secs": null, "current": null }),
        }
    }
}

impl Default for WallpaperService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{ChildProc, Spawner};
    use std::io;

    #[derive(Default)]
    struct FakeBackend {
        sets: Mutex<Vec<(PathBuf, Option<u64>, Mode)>>,
    }
    struct SharedBackend(Arc<FakeBackend>);
    impl StaticBackend for SharedBackend {
        fn set(&self, path: &Path, display: Option<u64>, mode: Mode) -> Result<(), WallpaperError> {
            if mode == Mode::Tile {
                return Err(WallpaperError::Unsupported("no tile".into()));
            }
            self.0
                .sets
                .lock()
                .unwrap()
                .push((path.to_path_buf(), display, mode));
            Ok(())
        }
        fn get(&self) -> Result<Vec<DisplayWallpaper>, WallpaperError> {
            Ok(vec![
                DisplayWallpaper {
                    id: 0,
                    path: Some(PathBuf::from("/os/known.png")),
                },
                DisplayWallpaper { id: 1, path: None },
            ])
        }
    }

    struct NoSpawn;
    impl Spawner for NoSpawn {
        fn spawn(&self, _: &LiveSpec) -> io::Result<Box<dyn ChildProc>> {
            Err(io::Error::new(io::ErrorKind::NotFound, "no renderer"))
        }
    }

    fn service() -> (tempfile::TempDir, WallpaperService, Arc<FakeBackend>) {
        let tmp = tempfile::tempdir().unwrap();
        let backend = Arc::new(FakeBackend::default());
        let sup = Arc::new(Supervisor::new(Box::new(NoSpawn), Policy::default(), None));
        let svc = WallpaperService::with_parts(
            Box::new(SharedBackend(Arc::clone(&backend))),
            Library::new(tmp.path().join("lib")),
            sup,
            Some(tmp.path().join("state.json")),
        );
        (tmp, svc, backend)
    }

    fn call(s: &WallpaperService, m: &str, p: Value) -> Result<Value, String> {
        s.handle(m, &p).expect("method handled")
    }

    #[test]
    fn unknown_namespace_is_not_handled() {
        let (_t, s, _) = service();
        assert!(s.handle("tiling.status", &Value::Null).is_none());
        assert!(s.handle("wallpaper.nope", &Value::Null).is_none());
    }

    #[test]
    fn set_validates_and_remembers() {
        let (t, s, b) = service();
        let img = t.path().join("a.png");
        std::fs::write(&img, b"x").unwrap();
        let p = img.to_string_lossy().into_owned();
        call(
            &s,
            "wallpaper.set",
            json!({"path": p, "display": 1, "mode": "fit"}),
        )
        .unwrap();
        assert_eq!(b.sets.lock().unwrap()[0], (img.clone(), Some(1), Mode::Fit));
        let got = call(&s, "wallpaper.get", Value::Null).unwrap();
        assert_eq!(got["displays"][0]["path"], "/os/known.png");
        assert_eq!(got["displays"][1]["path"], p);
        assert!(call(&s, "wallpaper.set", json!({"path": p, "mode": "tile"})).is_err());
        assert!(call(&s, "wallpaper.set", json!({"path": "rel.png"})).is_err());
        assert!(call(&s, "wallpaper.set", json!({"path": "/missing.png"})).is_err());
        assert!(call(&s, "wallpaper.set", json!({"path": p, "mode": "bogus"})).is_err());
        let vid = t.path().join("v.mp4");
        std::fs::write(&vid, b"x").unwrap();
        let err = call(&s, "wallpaper.set", json!({"path": vid})).unwrap_err();
        assert!(err.contains("live"));
        let state = std::fs::read_to_string(t.path().join("state.json")).unwrap();
        assert!(state.contains("a.png"));
    }

    #[test]
    fn library_methods_have_contract_shapes() {
        let (t, s, _) = service();
        let img = t.path().join("pic.jpg");
        std::fs::write(&img, b"abcd").unwrap();
        let item = call(&s, "wallpaper.library.add", json!({"path": img})).unwrap();
        assert_eq!(item["kind"], "image");
        assert_eq!(item["size"], 4);
        assert_eq!(item["name"], "pic.jpg");
        let list = call(&s, "wallpaper.library.list", Value::Null).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert!(call(&s, "wallpaper.library.remove", json!({"path": "../x.png"})).is_err());
        assert_eq!(
            call(
                &s,
                "wallpaper.library.remove",
                json!({"path": item["path"]})
            )
            .unwrap(),
            Value::Null
        );
    }

    #[test]
    fn live_scenes_status_and_missing_renderer() {
        let (_t, s, _) = service();
        let scenes = call(&s, "wallpaper.live.scenes", Value::Null).unwrap();
        assert_eq!(scenes[0]["id"], "scene:aurora");
        assert_eq!(
            call(&s, "wallpaper.live.status", Value::Null).unwrap(),
            json!({"running": false, "items": []})
        );
        let err = call(&s, "wallpaper.live.start", json!({"path": "scene:aurora"})).unwrap_err();
        assert!(err.contains("no renderer"));
        assert!(call(&s, "wallpaper.live.start", json!({"path": "scene:bogus"})).is_err());
        assert_eq!(
            call(&s, "wallpaper.live.stop", json!({})).unwrap(),
            Value::Null
        );
    }

    #[test]
    fn rotation_start_status_stop() {
        let (t, s, b) = service();
        let dir = t.path().join("pics");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.png"), b"x").unwrap();
        std::fs::write(dir.join("b.png"), b"x").unwrap();
        assert!(call(
            &s,
            "wallpaper.rotate.start",
            json!({"dir": dir, "interval_secs": 0})
        )
        .is_err());
        let st = call(
            &s,
            "wallpaper.rotate.start",
            json!({"dir": dir, "interval_secs": 3600}),
        )
        .unwrap();
        assert_eq!(st["running"], true);
        assert_eq!(st["interval_secs"], 3600);
        assert!(st["current"].as_str().unwrap().ends_with("a.png"));
        assert_eq!(b.sets.lock().unwrap().len(), 1);
        call(&s, "wallpaper.rotate.stop", Value::Null).unwrap();
        let st = call(&s, "wallpaper.rotate.status", Value::Null).unwrap();
        assert_eq!(
            st,
            json!({"running": false, "interval_secs": null, "current": null})
        );
        s.shutdown();
    }
}
