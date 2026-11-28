use crate::engine::TilingEngine;
use crate::hotkeys::Hotkeys;
use crate::modules::{self, Module};
use crate::protocol::{method, Request, Response};
use multibit_config::Config;
use multibit_layout::{Layout, Rect};
use multibit_platform::{HotkeyBackend, HotkeyCallback, WatchGuard, WindowBackend};
use multibit_stats::Collector;
use multibit_tiling::Direction;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

/// Quiet period that coalesces a burst of OS notifications into one reconcile.
const EVENT_DEBOUNCE: Duration = Duration::from_millis(40);
/// How often a hotkey registration that failed for lack of permission is retried.
const HOTKEY_RETRY: Duration = Duration::from_secs(5);

/// The effective configuration plus where it came from.
struct ConfigState {
    config: Config,
    path: Option<PathBuf>,
    /// Why the file could not be applied (the previous/default settings stay in effect).
    error: Option<String>,
}

struct HotkeyState {
    hotkeys: Hotkeys,
    last_retry: Instant,
}

pub struct Service {
    collector: Mutex<Collector>,
    windows: Box<dyn WindowBackend>,
    tiling: Mutex<TilingEngine>,
    modules: Vec<Box<dyn Module>>,
    config: Mutex<ConfigState>,
    hotkeys: Mutex<HotkeyState>,
    me: OnceLock<Weak<Service>>,
    // Held only to keep the OS subscription alive.
    watch: Mutex<Option<WatchGuard>>,
    ticks: AtomicU32,
}

impl Service {
    /// A service running on the built-in default configuration (no `config.toml`).
    pub fn new(windows: Box<dyn WindowBackend>) -> Self {
        Self::with_config_file(windows, None)
    }

    /// A service configured from `path` (missing file = defaults). A file that fails to parse
    /// leaves the defaults in effect and reports the error through `config.get`.
    pub fn with_config_file(windows: Box<dyn WindowBackend>, path: Option<PathBuf>) -> Self {
        let (config, error) = match &path {
            Some(p) => match Config::load(p) {
                Ok(config) => (config, None),
                Err(e) => (Config::default(), Some(e.to_string())),
            },
            None => (Config::default(), None),
        };
        Self {
            collector: Mutex::new(Collector::new()),
            windows,
            tiling: Mutex::new(TilingEngine::new(&config)),
            modules: modules::all(),
            config: Mutex::new(ConfigState {
                config,
                path,
                error,
            }),
            hotkeys: Mutex::new(HotkeyState {
                hotkeys: Hotkeys::new(),
                last_retry: Instant::now(),
            }),
            me: OnceLock::new(),
            watch: Mutex::new(None),
            ticks: AtomicU32::new(0),
        }
    }

    /// Why the config file was not applied, if it was not.
    pub fn config_error(&self) -> Option<String> {
        self.config.lock().ok().and_then(|c| c.error.clone())
    }

    pub fn handle(&self, request: Request) -> Response {
        let id = request.id;
        let response = match self.dispatch(&request) {
            Ok(value) => Response::ok(id, value),
            Err(message) => Response::err(id, message),
        };
        self.sync_events();
        response
    }

    /// Window notifications cost a scan of every app, so they run only while tiling is on.
    fn sync_events(&self) {
        let enabled = self.tiling.lock().map(|e| e.enabled()).unwrap_or(false);
        let watching = self.watch.lock().map(|w| w.is_some()).unwrap_or(false);
        if enabled == watching {
            return;
        }
        if !enabled {
            if let Ok(mut slot) = self.watch.lock() {
                *slot = None;
            }
            return;
        }
        if let Some(me) = self.me.get().and_then(Weak::upgrade) {
            if let Err(error) = me.start_events() {
                eprintln!("multibitd: no window change notifications ({error}); polling");
            }
        }
    }

    /// Reconcile tiling with the desktop and retry hotkeys that lacked permission. Called on
    /// OS notifications and by the daemon's slow safety poll.
    pub fn tick(&self) {
        // With notifications active the poll is only a safety net: every 4th call.
        let watching = self.watch.lock().map(|w| w.is_some()).unwrap_or(false);
        let n = self.ticks.fetch_add(1, Ordering::Relaxed);
        if !watching || n % 4 == 0 {
            self.reconcile();
        }
        self.retry_hotkeys();
    }

    fn reconcile(&self) {
        if let Ok(mut engine) = self.tiling.lock() {
            engine.tick(self.windows.as_ref());
        }
    }

    /// Put parked windows back before the daemon exits.
    pub fn shutdown(&self) {
        if let Ok(mut watch) = self.watch.lock() {
            *watch = None;
        }
        if let Ok(mut state) = self.hotkeys.lock() {
            state.hotkeys = Hotkeys::new();
        }
        for module in &self.modules {
            module.shutdown();
        }
        if let Ok(mut engine) = self.tiling.lock() {
            engine.shutdown(self.windows.as_ref());
        }
    }

    /// Subscribe to OS window/focus/display notifications and reconcile on each burst.
    /// Returns the reason when the backend has none; the caller then polls faster.
    pub fn start_events(self: &Arc<Self>) -> Result<(), multibit_platform::PlatformError> {
        let (tx, rx) = mpsc::channel::<()>();
        let tx = Mutex::new(tx);
        let guard = self.windows.watch(Box::new(move || {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(());
            }
        }))?;
        let weak = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("multibit-events".into())
            .spawn(move || {
                // Ends when the guard (and with it the sender) is dropped.
                while rx.recv().is_ok() {
                    while rx.recv_timeout(EVENT_DEBOUNCE).is_ok() {}
                    match weak.upgrade() {
                        Some(service) => service.reconcile(),
                        None => break,
                    }
                }
            })
            .map_err(|e| multibit_platform::PlatformError::Backend(e.to_string()))?;
        if let Ok(mut slot) = self.watch.lock() {
            *slot = Some(guard);
        }
        Ok(())
    }

    /// Register the configured global hotkeys with `backend`. Never fails: a missing
    /// permission or unsupported OS is reported through `hotkeys.status` and retried.
    pub fn start_hotkeys(self: &Arc<Self>, backend: Box<dyn HotkeyBackend>) {
        let _ = self.me.set(Arc::downgrade(self));
        if let Ok(mut state) = self.hotkeys.lock() {
            state.hotkeys.set_backend(backend);
        }
        self.register_hotkeys();
    }

    fn hotkey_callback(&self) -> HotkeyCallback {
        let me = self.me.get().cloned().unwrap_or_default();
        Box::new(move |id| {
            if let Some(service) = me.upgrade() {
                service.run_hotkey(id);
            }
        })
    }

    fn register_hotkeys(&self) {
        let entries = match self.config.lock() {
            Ok(c) => c.config.hotkey_entries().to_vec(),
            Err(_) => return,
        };
        let callback = self.hotkey_callback();
        if let Ok(mut state) = self.hotkeys.lock() {
            state.hotkeys.register(&entries, callback);
            state.last_retry = Instant::now();
        }
    }

    fn retry_hotkeys(&self) {
        let due = self
            .hotkeys
            .lock()
            .is_ok_and(|s| s.hotkeys.wants_retry() && s.last_retry.elapsed() >= HOTKEY_RETRY);
        if due {
            self.register_hotkeys();
        }
    }

    /// Run the action bound to hotkey registration `id`.
    fn run_hotkey(&self, id: u32) {
        let action = self.hotkeys.lock().ok().and_then(|s| {
            s.hotkeys
                .action(id)
                .map(|(m, p)| (m.to_string(), p.clone()))
        });
        let Some((method, params)) = action else {
            return;
        };
        let response = self.handle(Request {
            id: 0,
            method: method.clone(),
            params,
        });
        if let Some(error) = response.error {
            eprintln!("hotkey {method}: {error}");
        }
    }

    fn config_json(&self) -> Result<Value, String> {
        let state = self.config.lock().map_err(|e| e.to_string())?;
        let mut value = to_value(&state.config)?;
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "path".into(),
                state
                    .path
                    .as_ref()
                    .map_or(Value::Null, |p| json!(p.display().to_string())),
            );
            object.insert("error".into(), json!(state.error));
        }
        Ok(value)
    }

    /// Re-read `config.toml`. On any error the previous settings stay in effect.
    fn reload_config(&self) -> Result<Value, String> {
        let path = {
            let state = self.config.lock().map_err(|e| e.to_string())?;
            state.path.clone()
        };
        let loaded = match &path {
            Some(p) => Config::load(p),
            None => Ok(Config::default()),
        };
        let config = match loaded {
            Ok(config) => config,
            Err(e) => {
                let message = e.to_string();
                if let Ok(mut state) = self.config.lock() {
                    state.error = Some(message.clone());
                }
                return Err(message);
            }
        };
        {
            let mut state = self.config.lock().map_err(|e| e.to_string())?;
            state.config = config.clone();
            state.error = None;
        }
        let applied = self
            .engine()?
            .apply_config(self.windows.as_ref(), &config)
            .map_err(|e| e.to_string());
        self.register_hotkeys();
        applied?;
        self.config_json()
    }

    fn dispatch(&self, request: &Request) -> Result<Value, String> {
        let backend = self.windows.as_ref();
        let params = &request.params;
        if let Some(result) = self
            .modules
            .iter()
            .find_map(|m| m.handle(&request.method, params))
        {
            return result;
        }
        match request.method.as_str() {
            method::PING => Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "pid": std::process::id(),
                "exe": std::env::current_exe().ok().map(|p| p.display().to_string()),
            })),
            method::STATS_SNAPSHOT => {
                let mut collector = self.collector.lock().map_err(|e| e.to_string())?;
                to_value(&collector.snapshot())
            }
            method::PORTS_LIST => to_value(&multibit_ports::list().map_err(|e| e.to_string())?),
            method::PORTS_KILL => {
                multibit_ports::terminate(uint(params, "pid")?).map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::WINDOWS_LIST => to_value(&backend.list_windows().map_err(|e| e.to_string())?),
            method::WINDOWS_MANAGED => {
                to_value(&backend.managed_windows().map_err(|e| e.to_string())?)
            }
            method::WINDOWS_SET_FRAME => {
                let rect = Rect::new(
                    float(params, "x")?,
                    float(params, "y")?,
                    float(params, "width")?,
                    float(params, "height")?,
                );
                backend
                    .set_frames(&[(uint::<u64>(params, "id")?, rect)])
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::WINDOWS_FOCUS => {
                backend
                    .focus_window(uint::<u64>(params, "id")?)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_STATUS => to_value(&self.engine()?.status()),
            method::TILING_ENABLE => {
                let enabled = params
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or("params.enabled must be a boolean")?;
                self.engine()?
                    .set_enabled(backend, enabled)
                    .map_err(|e| e.to_string())?;
                to_value(&self.engine()?.status())
            }
            method::TILING_FOCUS => {
                let direction = direction(params)?;
                self.engine()?
                    .focus(backend, direction)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_SWAP => {
                let direction = direction(params)?;
                self.engine()?
                    .swap(backend, direction)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_WORKSPACE => {
                let workspace = uint::<usize>(params, "index")?;
                self.engine()?
                    .switch_workspace(backend, workspace)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_MOVE_TO_WORKSPACE => {
                let workspace = uint::<usize>(params, "index")?;
                self.engine()?
                    .move_to_workspace(backend, workspace)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_LAYOUT => {
                let name = params
                    .get("layout")
                    .and_then(Value::as_str)
                    .ok_or("params.layout must be a string")?;
                let layout = Layout::parse(name).ok_or_else(|| {
                    format!("unknown layout: {name} (dwindle, tall, wide, fullscreen)")
                })?;
                self.engine()?
                    .set_layout(backend, layout)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_TOGGLE_FLOAT => {
                self.engine()?
                    .toggle_float(backend)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_FOCUS_DISPLAY => {
                let direction = direction(params)?;
                self.engine()?
                    .focus_display(backend, direction)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_MOVE_TO_DISPLAY => {
                let direction = direction(params)?;
                self.engine()?
                    .move_to_display(backend, direction)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_BALANCE => {
                self.engine()?.balance(backend).map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_RESIZE => {
                let direction = direction(params)?;
                let amount = match params.get("amount") {
                    None | Some(Value::Null) => 0.05,
                    Some(_) => float(params, "amount")?,
                };
                self.engine()?
                    .resize(backend, direction, amount)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_CYCLE_LAYOUT => {
                self.engine()?
                    .cycle_layout(backend)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            method::TILING_TOGGLE_ENABLED => {
                let mut engine = self.engine()?;
                let enable = !engine.enabled();
                engine
                    .set_enabled(backend, enable)
                    .map_err(|e| e.to_string())?;
                to_value(&engine.status())
            }
            method::CONFIG_GET => self.config_json(),
            method::CONFIG_RELOAD => self.reload_config(),
            method::HOTKEYS_LIST => {
                let state = self.hotkeys.lock().map_err(|e| e.to_string())?;
                to_value(&state.hotkeys.rows())
            }
            method::HOTKEYS_STATUS => {
                let state = self.hotkeys.lock().map_err(|e| e.to_string())?;
                to_value(state.hotkeys.status())
            }
            other => Err(format!("unknown method: {other}")),
        }
    }

    fn engine(&self) -> Result<MutexGuard<'_, TilingEngine>, String> {
        self.tiling.lock().map_err(|e| e.to_string())
    }
}

fn uint<T: TryFrom<u64>>(params: &Value, key: &str) -> Result<T, String> {
    params
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|v| T::try_from(v).ok())
        .ok_or_else(|| format!("params.{key} must be a non-negative integer"))
}

fn float(params: &Value, key: &str) -> Result<f64, String> {
    params
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("params.{key} must be a number"))
}

fn direction(params: &Value) -> Result<Direction, String> {
    let name = params
        .get("direction")
        .and_then(Value::as_str)
        .ok_or("params.direction must be a string")?;
    Direction::parse(name)
        .ok_or_else(|| format!("unknown direction: {name} (left, right, up, down)"))
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use multibit_platform::UnsupportedBackend;

    fn service() -> Service {
        Service::new(Box::new(UnsupportedBackend("test")))
    }

    fn call(method: &str, params: Value) -> Response {
        service().handle(Request {
            id: 7,
            method: method.into(),
            params,
        })
    }

    #[test]
    fn echoes_request_id() {
        assert_eq!(call("ping", Value::Null).id, 7);
    }

    #[test]
    fn unknown_method_is_an_error() {
        assert!(call("nope", Value::Null)
            .error
            .unwrap()
            .contains("unknown method"));
    }

    #[test]
    fn kill_requires_a_pid() {
        assert!(call("ports.kill", json!({})).error.is_some());
    }

    #[test]
    fn unsupported_window_backend_surfaces_as_error() {
        assert!(call("windows.list", Value::Null)
            .error
            .unwrap()
            .contains("not implemented"));
    }

    #[test]
    fn enabling_tiling_on_an_unsupported_backend_fails_and_stays_disabled() {
        let service = service();
        let response = service.handle(Request {
            id: 1,
            method: "tiling.enable".into(),
            params: json!({"enabled": true}),
        });
        assert!(response.error.unwrap().contains("not implemented"));
        let status = service.handle(Request {
            id: 2,
            method: "tiling.status".into(),
            params: Value::Null,
        });
        assert_eq!(status.result.unwrap()["enabled"], json!(false));
    }

    #[test]
    fn tiling_commands_validate_their_params_before_touching_the_desktop() {
        assert!(call("tiling.focus", json!({"direction": "sideways"}))
            .error
            .unwrap()
            .contains("unknown direction"));
        assert!(call("tiling.layout", json!({"layout": "spiral"}))
            .error
            .unwrap()
            .contains("unknown layout"));
        assert!(call("tiling.workspace", json!({}))
            .error
            .unwrap()
            .contains("params.index"));
    }

    use multibit_platform::{HotkeyBinding, HotkeyGuard, PlatformError, WindowId, WindowInfo};

    /// One display, no windows.
    struct EmptyDesktop;

    impl WindowBackend for EmptyDesktop {
        fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
            Ok(Vec::new())
        }
        fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
            Ok(Vec::new())
        }
        fn set_frames(&self, _: &[(WindowId, Rect)]) -> Result<(), PlatformError> {
            Ok(())
        }
        fn focus_window(&self, _: WindowId) -> Result<(), PlatformError> {
            Ok(())
        }
        fn focused_window(&self) -> Result<Option<WindowId>, PlatformError> {
            Ok(None)
        }
        fn display_area(&self) -> Result<Rect, PlatformError> {
            Ok(Rect::new(0.0, 0.0, 1000.0, 800.0))
        }
    }

    type Captured = Arc<Mutex<Option<(Vec<HotkeyBinding>, HotkeyCallback)>>>;

    struct FakeHotkeys(Captured);

    impl HotkeyBackend for FakeHotkeys {
        fn register(
            &self,
            bindings: Vec<HotkeyBinding>,
            on_trigger: HotkeyCallback,
        ) -> Result<HotkeyGuard, PlatformError> {
            *self.0.lock().unwrap() = Some((bindings, on_trigger));
            Ok(HotkeyGuard::new(()))
        }
    }

    fn rpc(service: &Service, method: &str, params: Value) -> Response {
        service.handle(Request {
            id: 1,
            method: method.into(),
            params,
        })
    }

    fn temp_config(text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "multibit-core-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn hotkey_triggers_dispatch_the_bound_method() {
        let service = Arc::new(Service::new(Box::new(EmptyDesktop)));
        let captured: Captured = Arc::default();
        service.start_hotkeys(Box::new(FakeHotkeys(Arc::clone(&captured))));
        let guard = captured.lock().unwrap();
        let (bindings, callback) = guard.as_ref().unwrap();
        // The default alt+shift+e toggles tiling.
        let toggle = bindings
            .iter()
            .find(|b| b.chord == multibit_platform::Chord::parse("alt+shift+e").unwrap())
            .unwrap()
            .id;
        callback(toggle);
        let status = rpc(&service, "tiling.status", Value::Null).result.unwrap();
        assert_eq!(status["enabled"], json!(true));
        callback(toggle);
        let status = rpc(&service, "tiling.status", Value::Null).result.unwrap();
        assert_eq!(status["enabled"], json!(false));
    }

    #[test]
    fn hotkeys_list_and_status_reflect_the_registration() {
        let service = Arc::new(Service::new(Box::new(EmptyDesktop)));
        let before = rpc(&service, "hotkeys.status", Value::Null).result.unwrap();
        assert_eq!(before["enabled"], json!(false));
        service.start_hotkeys(Box::new(FakeHotkeys(Arc::default())));
        let status = rpc(&service, "hotkeys.status", Value::Null).result.unwrap();
        assert_eq!(status["enabled"], json!(true));
        assert_eq!(status["permission_ok"], json!(true));
        let rows = rpc(&service, "hotkeys.list", Value::Null).result.unwrap();
        let row = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["chord"] == "alt+h")
            .unwrap();
        assert_eq!(row["method"], "tiling.focus");
        assert_eq!(row["params"]["direction"], "left");
        assert_eq!(row["registered"], json!(true));
    }

    #[test]
    fn denied_permission_keeps_the_service_running() {
        struct Denied;
        impl HotkeyBackend for Denied {
            fn register(
                &self,
                _: Vec<HotkeyBinding>,
                _: HotkeyCallback,
            ) -> Result<HotkeyGuard, PlatformError> {
                Err(PlatformError::PermissionDenied("Accessibility"))
            }
        }
        let service = Arc::new(Service::new(Box::new(EmptyDesktop)));
        service.start_hotkeys(Box::new(Denied));
        let status = rpc(&service, "hotkeys.status", Value::Null).result.unwrap();
        assert_eq!(status["enabled"], json!(false));
        assert_eq!(status["permission_ok"], json!(false));
        assert!(status["error"].as_str().unwrap().contains("Accessibility"));
        assert!(rpc(&service, "ping", Value::Null).error.is_none());
    }

    #[test]
    fn config_get_serializes_defaults() {
        let config = call("config.get", Value::Null).result.unwrap();
        assert_eq!(config["tiling"]["workspaces"], json!(10));
        assert!(config["hotkeys"]["alt+h"]["method"].is_string());
        assert!(config["float_rules"].is_array());
    }

    #[test]
    fn config_reload_applies_the_file_and_reports_errors_without_losing_state() {
        let path = temp_config("[tiling]\ngap = 3\nworkspaces = 4\n");
        let service = Service::with_config_file(Box::new(EmptyDesktop), Some(path.clone()));
        let config = rpc(&service, "config.get", Value::Null).result.unwrap();
        assert_eq!(config["tiling"]["workspaces"], json!(4));

        std::fs::write(&path, "[tiling]\nworkspaces = 6\n").unwrap();
        let reloaded = rpc(&service, "config.reload", Value::Null).result.unwrap();
        assert_eq!(reloaded["tiling"]["workspaces"], json!(6));

        std::fs::write(&path, "[tiling]\nmain_ratio = 5\n").unwrap();
        let failed = rpc(&service, "config.reload", Value::Null);
        assert!(failed.error.unwrap().contains("tiling.main_ratio"));
        let kept = rpc(&service, "config.get", Value::Null).result.unwrap();
        assert_eq!(kept["tiling"]["workspaces"], json!(6));
        assert!(kept["error"].as_str().unwrap().contains("main_ratio"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_invalid_config_file_at_startup_falls_back_to_defaults() {
        let path = temp_config("[tiling\n");
        let service = Service::with_config_file(Box::new(EmptyDesktop), Some(path.clone()));
        assert!(service.config_error().is_some());
        let config = rpc(&service, "config.get", Value::Null).result.unwrap();
        assert_eq!(config["tiling"]["workspaces"], json!(10));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn display_commands_validate_params() {
        assert!(call("tiling.focus_display", json!({}))
            .error
            .unwrap()
            .contains("params.direction"));
        assert!(
            call("tiling.resize", json!({"direction": "left", "amount": "x"}))
                .error
                .unwrap()
                .contains("params.amount")
        );
    }
}
