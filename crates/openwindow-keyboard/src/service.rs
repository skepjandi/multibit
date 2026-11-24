//! `keyboard.*` JSON methods, the OS backend lifecycle and the helper threads.
//!
//! Remapping grabs every key press, so it is opt-in (`keyboard.enable`) and has three safety
//! nets: it starts disabled, a failed or invalid configuration never starts it, and holding
//! Left+Right Shift and Left+Right Control for [`crate::EMERGENCY_HOLD_MS`] switches it off.

use crate::engine::{Engine, HostAction, Output};
use crate::keys::{field_kind, key_name, names_of, parse_key, KEY_FIELDS};
use crate::model::{Config, Profile};
use openwindow_platform::{
    Handled, InputAction, InputEvent, Key, KeyHandler, KeyboardBackend, KeyboardGuard,
    PlatformError,
};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(300);
const RETRY: Duration = Duration::from_secs(5);
const VIEWER_LIMIT: usize = 200;
const MAX_IMPORT_BYTES: usize = 2_000_000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Key log for the event viewer. Off by default: it records what is typed.
#[derive(Default)]
struct Viewer {
    enabled: AtomicBool,
    next: Mutex<(u64, VecDeque<Value>)>,
}

impl Viewer {
    fn record(&self, event: &InputEvent, out: &Output) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let produced: Vec<Value> = out
            .handled
            .actions
            .iter()
            .filter_map(|a| match a {
                InputAction::Key { key, down, .. } => {
                    Some(json!({"key": key_name(*key), "down": down}))
                }
                _ => None,
            })
            .collect();
        let mut guard = lock(&self.next);
        guard.0 += 1;
        let seq = guard.0;
        guard.1.push_back(json!({
            "seq": seq,
            "key": key_name(event.key),
            "field": crate::keys::field_of(event.key.kind),
            "down": event.down,
            "repeat": event.repeat,
            "passed": out.handled.pass,
            "output": produced,
        }));
        while guard.1.len() > VIEWER_LIMIT {
            guard.1.pop_front();
        }
    }

    fn clear(&self) {
        lock(&self.next).1.clear();
    }

    fn events_since(&self, since: u64) -> Vec<Value> {
        lock(&self.next)
            .1
            .iter()
            .filter(|e| e["seq"].as_u64().unwrap_or(0) > since)
            .cloned()
            .collect()
    }
}

/// Runs on the backend's event thread; only locks the engine and forwards.
struct Handler {
    engine: Arc<Mutex<Engine>>,
    host: Sender<HostAction>,
    viewer: Arc<Viewer>,
}

impl Handler {
    fn forward(&self, out: Output) -> Handled {
        for action in out.host {
            let _ = self.host.send(action);
        }
        out.handled
    }
}

impl KeyHandler for Handler {
    fn input(&mut self, event: InputEvent) -> Handled {
        let out = lock(&self.engine).input(event);
        self.viewer.record(&event, &out);
        self.forward(out)
    }

    fn motion(&mut self, dx: i32, dy: i32, time_ms: u64) -> Handled {
        let out = lock(&self.engine).motion(dx, dy, time_ms);
        self.forward(out)
    }

    fn tick(&mut self, time_ms: u64) -> Vec<InputAction> {
        let out = lock(&self.engine).tick(time_ms);
        self.forward(out).actions
    }
}

struct Running {
    engine: Arc<Mutex<Engine>>,
    // Dropping the guard stops the backend and releases every key it still holds.
    _guard: KeyboardGuard,
    uses_frontmost: bool,
    uses_input_source: bool,
}

struct State {
    config: Config,
    config_error: Option<String>,
    warnings: Vec<String>,
    running: Option<Running>,
    /// Why remapping is enabled but not running (permission, backend, invalid rules).
    run_error: Option<String>,
    permission_ok: bool,
    last_retry: Instant,
    host_error: Option<String>,
}

struct Inner {
    path: PathBuf,
    backend: Arc<dyn KeyboardBackend>,
    state: Mutex<State>,
    host: Sender<HostAction>,
    viewer: Arc<Viewer>,
}

pub struct KeyboardService {
    inner: Arc<Inner>,
    stop: Sender<()>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl KeyboardService {
    /// The real backend, `keyboard.json` in the OpenWindow config directory.
    pub fn new() -> Self {
        Self::with_backend(
            openwindow_config::config_dir().join("keyboard.json"),
            Arc::from(openwindow_platform::default_keyboard()),
        )
    }

    pub fn with_backend(path: PathBuf, backend: Arc<dyn KeyboardBackend>) -> Self {
        let (config, config_error) = Config::load(&path);
        let (host, host_rx) = mpsc::channel();
        let inner = Arc::new(Inner {
            path,
            backend,
            state: Mutex::new(State {
                config,
                config_error,
                warnings: Vec::new(),
                running: None,
                run_error: None,
                permission_ok: true,
                last_retry: Instant::now(),
                host_error: None,
            }),
            host,
            viewer: Arc::new(Viewer::default()),
        });
        inner.apply();
        let (stop, stop_rx) = mpsc::channel::<()>();
        let mut workers = Vec::new();
        let host_inner = Arc::clone(&inner);
        if let Ok(h) = std::thread::Builder::new()
            .name("openwindow-keyboard-host".into())
            .spawn(move || {
                // Ends when every sender (the service and any handler) is gone.
                while let Ok(action) = host_rx.recv() {
                    run_host_action(&host_inner, action);
                }
            })
        {
            workers.push(h);
        }
        let poll_inner = Arc::clone(&inner);
        if let Ok(h) = std::thread::Builder::new()
            .name("openwindow-keyboard-poll".into())
            .spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = stop_rx.recv_timeout(POLL) {
                    poll_inner.poll();
                }
            })
        {
            workers.push(h);
        }
        Self {
            inner,
            stop,
            workers: Mutex::new(workers),
        }
    }

    /// `None` when `method` is outside `keyboard.*`.
    pub fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        let name = method.strip_prefix("keyboard.")?;
        Some(self.inner.dispatch(name, params))
    }

    /// Stop remapping (releasing held keys) and the helper threads.
    pub fn shutdown(&self) {
        {
            let mut state = lock(&self.inner.state);
            state.running = None;
        }
        let _ = self.stop.send(());
        let workers = std::mem::take(&mut *lock(&self.workers));
        for w in workers {
            if w.thread().id() != std::thread::current().id() {
                // The host thread ends only when all senders drop; detach it instead of
                // blocking shutdown on a running shell command.
                if w.is_finished() || w.thread().name() == Some("openwindow-keyboard-poll") {
                    let _ = w.join();
                }
            }
        }
    }
}

impl Default for KeyboardService {
    fn default() -> Self {
        Self::new()
    }
}

fn ok() -> Result<Value, String> {
    Ok(Value::Null)
}

fn str_param<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{key}` (string) is required"))
}

fn index_param(params: &Value, key: &str) -> Result<usize, String> {
    params
        .get(key)
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .ok_or_else(|| format!("`{key}` (non-negative integer) is required"))
}

impl Inner {
    /// Rebuilds the engine from the selected profile and (re)starts or stops the backend.
    fn apply(&self) {
        let mut state = lock(&self.state);
        self.apply_locked(&mut state);
    }

    fn apply_locked(&self, state: &mut State) {
        state.running = None;
        state.run_error = None;
        state.warnings.clear();
        let built = match state.config.build_engine() {
            Ok(b) => b,
            Err(e) => {
                state.run_error = Some(e.to_string());
                return;
            }
        };
        state.warnings = built.warnings.clone();
        if !state.config.openwindow.enabled {
            return;
        }
        let engine = Arc::new(Mutex::new(built.engine));
        let handler = Handler {
            engine: Arc::clone(&engine),
            host: self.host.clone(),
            viewer: Arc::clone(&self.viewer),
        };
        state.last_retry = Instant::now();
        match self.backend.start(Box::new(handler)) {
            Ok(guard) => {
                state.permission_ok = true;
                state.running = Some(Running {
                    engine,
                    _guard: guard,
                    uses_frontmost: built.uses_frontmost,
                    uses_input_source: built.uses_input_source,
                });
            }
            Err(e) => {
                state.permission_ok = !matches!(e, PlatformError::PermissionDenied(_));
                state.run_error = Some(e.to_string());
            }
        }
    }

    /// Frontmost app / input source, the emergency stop and permission retries.
    fn poll(&self) {
        let mut state = lock(&self.state);
        if !state.config.openwindow.enabled {
            return;
        }
        let Some(running) = &state.running else {
            if state.last_retry.elapsed() >= RETRY {
                self.apply_locked(&mut state);
            }
            return;
        };
        let engine = Arc::clone(&running.engine);
        let (app, source) = (running.uses_frontmost, running.uses_input_source);
        if lock(&engine).take_emergency() {
            state.config.openwindow.enabled = false;
            state.run_error = Some(
                "emergency stop: Left/Right Shift and Left/Right Control were held together".into(),
            );
            state.running = None;
            let _ = state.config.save(&self.path);
            return;
        }
        drop(state);
        if app {
            if let Ok(found) = self.backend.frontmost_app() {
                lock(&engine).set_frontmost(found);
            }
        }
        if source {
            if let Ok(found) = self.backend.input_source() {
                lock(&engine).set_input_source(found);
            }
        }
    }

    fn save_and_apply(&self, state: &mut State) -> Result<(), String> {
        state.config.validate().map_err(|e| e.to_string())?;
        state.config.save(&self.path).map_err(|e| e.to_string())?;
        state.config_error = None;
        self.apply_locked(state);
        Ok(())
    }

    /// Edits a copy of the config; commits (validate, save, apply) only if the edit is valid.
    fn edit<T>(&self, change: impl FnOnce(&mut Config) -> Result<T, String>) -> Result<T, String> {
        let mut state = lock(&self.state);
        let previous = state.config.clone();
        let result = change(&mut state.config);
        match result.and_then(|value| self.save_and_apply(&mut state).map(|()| value)) {
            Ok(value) => Ok(value),
            Err(e) => {
                state.config = previous;
                Err(e)
            }
        }
    }

    fn status(&self) -> Value {
        let state = lock(&self.state);
        json!({
            "enabled": state.config.openwindow.enabled,
            "running": state.running.is_some(),
            "permission_ok": state.permission_ok,
            "error": state.run_error,
            "config_path": self.path,
            "config_error": state.config_error,
            "warnings": state.warnings,
            "profile": state.config.selected().map(|p| p.name.clone()),
            "viewer": self.viewer.enabled.load(Ordering::Relaxed),
            "host_error": state.host_error,
            "emergency_stop": "hold left shift + right shift + left control + right control for 3 seconds",
        })
    }

    fn dispatch(&self, name: &str, params: &Value) -> Result<Value, String> {
        match name {
            "status" => Ok(self.status()),
            "enable" => {
                let on = params
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or("`enabled` (bool) is required")?;
                self.edit(|c| {
                    c.openwindow.enabled = on;
                    Ok(())
                })?;
                Ok(self.status())
            }
            "reload" => {
                let mut state = lock(&self.state);
                let (config, error) = Config::load(&self.path);
                state.config = config;
                state.config_error = error;
                self.apply_locked(&mut state);
                drop(state);
                Ok(self.status())
            }
            "config.get" => {
                Ok(serde_json::to_value(&lock(&self.state).config).map_err(|e| e.to_string())?)
            }
            "config.set" => {
                let config: Config = serde_json::from_value(
                    params
                        .get("config")
                        .cloned()
                        .ok_or("`config` is required")?,
                )
                .map_err(|e| e.to_string())?;
                self.edit(|c| {
                    *c = config;
                    Ok(())
                })?;
                Ok(self.status())
            }
            "profiles.list" => {
                let state = lock(&self.state);
                Ok(json!(state
                    .config
                    .profiles
                    .iter()
                    .map(|p| json!({"name": p.name, "selected": p.selected}))
                    .collect::<Vec<_>>()))
            }
            "profiles.select" => {
                let target = str_param(params, "name")?.to_string();
                self.edit(|c| select_profile(c, &target))?;
                ok()
            }
            "profiles.add" => {
                let new = str_param(params, "name")?.to_string();
                let copy = params.get("copy_from").and_then(Value::as_str);
                self.edit(|c| {
                    let mut profile = match copy {
                        Some(from) => c
                            .profiles
                            .iter()
                            .find(|p| p.name == from)
                            .cloned()
                            .ok_or_else(|| format!("no profile `{from}`"))?,
                        None => Profile::new(&new),
                    };
                    profile.name = new;
                    profile.selected = false;
                    c.profiles.push(profile);
                    Ok(())
                })?;
                ok()
            }
            "profiles.rename" => {
                let (from, to) = (str_param(params, "name")?, str_param(params, "new_name")?);
                self.edit(|c| {
                    let p = c
                        .profiles
                        .iter_mut()
                        .find(|p| p.name == from)
                        .ok_or_else(|| format!("no profile `{from}`"))?;
                    p.name = to.to_string();
                    Ok(())
                })?;
                ok()
            }
            "profiles.remove" => {
                let target = str_param(params, "name")?;
                self.edit(|c| {
                    let i = c
                        .profiles
                        .iter()
                        .position(|p| p.name == target)
                        .ok_or_else(|| format!("no profile `{target}`"))?;
                    if c.profiles[i].selected {
                        return Err("the selected profile cannot be removed".into());
                    }
                    c.profiles.remove(i);
                    Ok(())
                })?;
                ok()
            }
            "simple.list" => {
                let state = lock(&self.state);
                let p = state.config.selected().ok_or("no profile is selected")?;
                Ok(json!({
                    "simple_modifications": p.simple_modifications,
                    "fn_function_keys": p.fn_function_keys,
                }))
            }
            "simple.set" => {
                let list = which_simple(params)?;
                let from = params.get("from").cloned().ok_or("`from` is required")?;
                let to = params.get("to").cloned().ok_or("`to` is required")?;
                self.edit(|c| {
                    let entries = simple_list(c, list)?;
                    let entry = json!({"from": from, "to": to});
                    match entries.iter_mut().find(|e| e["from"] == from) {
                        Some(existing) => *existing = entry,
                        None => entries.push(entry),
                    }
                    Ok(())
                })?;
                ok()
            }
            "simple.remove" => {
                let list = which_simple(params)?;
                let from = params.get("from").cloned().ok_or("`from` is required")?;
                self.edit(|c| {
                    let entries = simple_list(c, list)?;
                    let before = entries.len();
                    entries.retain(|e| e["from"] != from);
                    (entries.len() != before)
                        .then_some(())
                        .ok_or_else(|| "no such modification".to_string())
                })?;
                ok()
            }
            "rules.list" => {
                let state = lock(&self.state);
                let p = state.config.selected().ok_or("no profile is selected")?;
                Ok(json!(p
                    .complex_modifications
                    .rules
                    .iter()
                    .enumerate()
                    .map(|(i, r)| json!({
                        "index": i,
                        "description": r.get("description"),
                        "enabled": r.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                        "manipulators": r.get("manipulators").and_then(Value::as_array).map_or(0, Vec::len),
                    }))
                    .collect::<Vec<_>>()))
            }
            "rules.get" => {
                let i = index_param(params, "index")?;
                let state = lock(&self.state);
                let p = state.config.selected().ok_or("no profile is selected")?;
                p.complex_modifications
                    .rules
                    .get(i)
                    .cloned()
                    .ok_or_else(|| format!("no rule {i}"))
            }
            "rules.add" => {
                let rule = params.get("rule").cloned().ok_or("`rule` is required")?;
                let at = params
                    .get("index")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize);
                self.edit(|c| {
                    let rules = rules_of(c)?;
                    insert_rule(rules, rule, at)
                })?;
                ok()
            }
            "rules.replace" => {
                let i = index_param(params, "index")?;
                let rule = params.get("rule").cloned().ok_or("`rule` is required")?;
                self.edit(|c| {
                    let rules = rules_of(c)?;
                    *rules.get_mut(i).ok_or_else(|| format!("no rule {i}"))? = rule;
                    Ok(())
                })?;
                ok()
            }
            "rules.remove" => {
                let i = index_param(params, "index")?;
                self.edit(|c| {
                    let rules = rules_of(c)?;
                    (i < rules.len())
                        .then(|| rules.remove(i))
                        .map(|_| ())
                        .ok_or_else(|| format!("no rule {i}"))
                })?;
                ok()
            }
            "rules.set_enabled" => {
                let i = index_param(params, "index")?;
                let on = params
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or("`enabled` (bool) is required")?;
                self.edit(|c| {
                    let rules = rules_of(c)?;
                    let rule = rules
                        .get_mut(i)
                        .and_then(Value::as_object_mut)
                        .ok_or_else(|| format!("no rule {i}"))?;
                    rule.insert("enabled".into(), Value::Bool(on));
                    Ok(())
                })?;
                ok()
            }
            "rules.move" => {
                let (from, to) = (index_param(params, "from")?, index_param(params, "to")?);
                self.edit(|c| {
                    let rules = rules_of(c)?;
                    if from >= rules.len() || to >= rules.len() {
                        return Err("rule index out of range".into());
                    }
                    let rule = rules.remove(from);
                    rules.insert(to, rule);
                    Ok(())
                })?;
                ok()
            }
            "rules.import" => {
                let text = import_text(params)?;
                let imported = parse_import(&text)?;
                let count = imported.len();
                self.edit(|c| {
                    let rules = rules_of(c)?;
                    rules.extend(imported);
                    Ok(())
                })?;
                Ok(json!({ "imported": count }))
            }
            "variables.get" => {
                let state = lock(&self.state);
                let vars = state.running.as_ref().map_or_else(Map::new, |r| {
                    lock(&r.engine)
                        .variables()
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect()
                });
                Ok(Value::Object(vars))
            }
            "variables.set" => {
                let name = str_param(params, "name")?;
                let value = params.get("value").filter(|v| !v.is_null()).cloned();
                if let Some(v) = &value {
                    if !(v.is_boolean() || v.is_string() || v.as_i64().is_some()) {
                        return Err("`value` must be an integer, boolean or string".into());
                    }
                }
                let state = lock(&self.state);
                let running = state.running.as_ref().ok_or("remapping is not running")?;
                lock(&running.engine).set_variable(name, value);
                ok()
            }
            "keys.list" => {
                let field = params
                    .get("field")
                    .and_then(Value::as_str)
                    .unwrap_or("key_code");
                let kind = field_kind(field).ok_or_else(|| {
                    format!(
                        "`field` must be one of {}",
                        KEY_FIELDS
                            .iter()
                            .map(|(f, _)| *f)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })?;
                Ok(json!(names_of(kind)))
            }
            "viewer.enable" => {
                let on = params
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or("`enabled` (bool) is required")?;
                self.viewer.enabled.store(on, Ordering::Relaxed);
                if !on {
                    self.viewer.clear();
                }
                ok()
            }
            "viewer.events" => {
                let since = params.get("since").and_then(Value::as_u64).unwrap_or(0);
                Ok(json!(self.viewer.events_since(since)))
            }
            "viewer.clear" => {
                self.viewer.clear();
                ok()
            }
            "simulate" => self.simulate(params),
            _ => Err(format!("unknown method keyboard.{name}")),
        }
    }

    /// Runs scripted key events through a fresh engine built from the current (or given)
    /// configuration; touches no OS state.
    fn simulate(&self, params: &Value) -> Result<Value, String> {
        let config: Config = match params.get("config") {
            Some(c) => serde_json::from_value(c.clone()).map_err(|e| e.to_string())?,
            None => lock(&self.state).config.clone(),
        };
        let mut engine = config.build_engine().map_err(|e| e.to_string())?.engine;
        if let Some(app) = params.get("frontmost_application").and_then(Value::as_str) {
            engine.set_frontmost(Some(openwindow_platform::AppInfo {
                bundle_id: Some(app.to_string()),
                path: None,
            }));
        }
        let events = params
            .get("events")
            .and_then(Value::as_array)
            .ok_or("`events` (array) is required")?;
        let mut script = Vec::new();
        for (i, e) in events.iter().enumerate() {
            script.push(parse_sim_event(e).map_err(|m| format!("events[{i}]: {m}"))?);
        }
        let end = params.get("until_ms").and_then(Value::as_u64);
        let mut steps = Vec::new();
        let mut clock = 0u64;
        for (key, down, at) in script {
            clock = advance(&mut engine, clock, at, &mut steps);
            let out = engine.input(InputEvent {
                key,
                down,
                repeat: false,
                keyboard_type: None,
                time_ms: at,
            });
            steps.push(step_json(
                at,
                &format!("{} {}", key_name(key), if down { "down" } else { "up" }),
                &out,
            ));
        }
        if let Some(end) = end {
            advance(&mut engine, clock, end, &mut steps);
        }
        Ok(json!({ "steps": steps, "variables": engine.variables() }))
    }
}

/// Ticks every 10 ms from `from` up to `to`, recording only the ticks that produced output.
fn advance(engine: &mut Engine, from: u64, to: u64, steps: &mut Vec<Value>) -> u64 {
    let mut t = from;
    while t < to {
        t = (t + 10).min(to);
        let out = engine.tick(t);
        if !out.handled.actions.is_empty() || !out.host.is_empty() {
            steps.push(step_json(t, "timer", &out));
        }
    }
    t
}

fn step_json(at: u64, input: &str, out: &Output) -> Value {
    let actions: Vec<Value> = out
        .handled
        .actions
        .iter()
        .map(|a| match a {
            InputAction::Key { key, down, repeat, flags } => json!({
                "type": "key", "key": key_name(*key), "down": down, "repeat": repeat, "flags": flags.0,
            }),
            InputAction::Pointer { dx, dy, vertical, horizontal } => json!({
                "type": "pointer", "dx": dx, "dy": dy, "vertical": vertical, "horizontal": horizontal,
            }),
            InputAction::SetCursor { x, y, screen } => json!({
                "type": "set_cursor", "x": x, "y": y, "screen": screen,
            }),
            InputAction::DoubleClick { button } => json!({"type": "double_click", "button": button}),
        })
        .collect();
    let host: Vec<String> = out.host.iter().map(|h| format!("{h:?}")).collect();
    json!({
        "at": at,
        "input": input,
        "passed": out.handled.pass,
        "actions": actions,
        "host": host,
    })
}

fn parse_sim_event(e: &Value) -> Result<(Key, bool, u64), String> {
    let obj = e.as_object().ok_or("must be an object")?;
    let (field, kind) = KEY_FIELDS
        .iter()
        .find(|(f, _)| obj.contains_key(*f))
        .ok_or("needs key_code / consumer_key_code / pointing_button ...")?;
    let name = obj[*field].as_str().ok_or("key name must be a string")?;
    let key = parse_key(*kind, name).ok_or_else(|| format!("unknown key `{name}`"))?;
    let down = obj
        .get("down")
        .and_then(Value::as_bool)
        .ok_or("`down` (bool) is required")?;
    let at = obj
        .get("at")
        .and_then(Value::as_u64)
        .ok_or("`at` (milliseconds) is required")?;
    Ok((key, down, at))
}

fn which_simple(params: &Value) -> Result<&'static str, String> {
    match params
        .get("list")
        .and_then(Value::as_str)
        .unwrap_or("simple_modifications")
    {
        "simple_modifications" => Ok("simple_modifications"),
        "fn_function_keys" => Ok("fn_function_keys"),
        _ => Err("`list` must be simple_modifications or fn_function_keys".into()),
    }
}

fn simple_list<'a>(c: &'a mut Config, list: &str) -> Result<&'a mut Vec<Value>, String> {
    let p = c.selected_mut().ok_or("no profile is selected")?;
    Ok(if list == "fn_function_keys" {
        &mut p.fn_function_keys
    } else {
        &mut p.simple_modifications
    })
}

fn rules_of(c: &mut Config) -> Result<&mut Vec<Value>, String> {
    Ok(&mut c
        .selected_mut()
        .ok_or("no profile is selected")?
        .complex_modifications
        .rules)
}

fn insert_rule(rules: &mut Vec<Value>, rule: Value, at: Option<usize>) -> Result<(), String> {
    match at {
        Some(i) if i > rules.len() => Err(format!("index {i} is past the end ({})", rules.len())),
        Some(i) => {
            rules.insert(i, rule);
            Ok(())
        }
        None => {
            rules.push(rule);
            Ok(())
        }
    }
}

fn select_profile(c: &mut Config, name: &str) -> Result<(), String> {
    if !c.profiles.iter().any(|p| p.name == name) {
        return Err(format!("no profile `{name}`"));
    }
    for p in &mut c.profiles {
        p.selected = p.name == name;
    }
    Ok(())
}

fn import_text(params: &Value) -> Result<String, String> {
    if let Some(json) = params.get("json") {
        return Ok(match json {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        });
    }
    if let Some(path) = params.get("path").and_then(Value::as_str) {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        if bytes.len() > MAX_IMPORT_BYTES {
            return Err("the file is too large to be a rule set".into());
        }
        return String::from_utf8(bytes).map_err(|_| "the file is not UTF-8".to_string());
    }
    if let Some(url) = params.get("url").and_then(Value::as_str) {
        return fetch(url);
    }
    Err("one of `json`, `path` or `url` is required".into())
}

/// HTTPS only; delegated to `curl` so the daemon needs no TLS stack of its own.
fn fetch(url: &str) -> Result<String, String> {
    if !url.starts_with("https://") {
        return Err("only https:// URLs can be imported".into());
    }
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "20",
        ])
        .args(["--proto", "=https", "--max-filesize", "2000000", "--", url])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "download failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout).map_err(|_| "the download is not UTF-8".to_string())
}

/// A Karabiner rule set (`{"title":..,"rules":[..]}`), a bare rule list, or one rule.
fn parse_import(text: &str) -> Result<Vec<Value>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    match value {
        Value::Object(mut o) => match o.remove("rules") {
            Some(Value::Array(rules)) => Ok(rules),
            Some(_) => Err("`rules` must be an array".into()),
            None if o.contains_key("manipulators") => Ok(vec![Value::Object(o)]),
            None => Err("expected `rules` or a rule with `manipulators`".into()),
        },
        Value::Array(rules) => Ok(rules),
        _ => Err("expected a JSON object or array".into()),
    }
}

fn run_host_action(inner: &Inner, action: HostAction) {
    let result = host_command(&action).map(|mut command| {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    });
    let outcome = match result {
        Ok(mut command) => command
            .spawn()
            .and_then(|mut child| child.wait().map(|_| ()))
            .map_err(|e| e.to_string()),
        Err(message) => Err(message),
    };
    lock(&inner.state).host_error = outcome.err();
}

#[cfg(unix)]
fn shell(command: &str) -> Command {
    let mut c = Command::new("/bin/sh");
    c.args(["-c", command]);
    c
}

#[cfg(windows)]
fn shell(command: &str) -> Command {
    let mut c = Command::new("cmd");
    c.args(["/C", command]);
    c
}

fn host_command(action: &HostAction) -> Result<Command, String> {
    match action {
        HostAction::Shell(command) => Ok(shell(command)),
        HostAction::Notification { text, .. } if text.is_empty() => {
            Err("empty notification".into())
        }
        #[cfg(target_os = "macos")]
        HostAction::Notification { text, .. } => {
            let mut c = Command::new("/usr/bin/osascript");
            c.args([
                "-e",
                "on run argv",
                "-e",
                "display notification (item 1 of argv) with title \"OpenWindow\"",
                "-e",
                "end run",
                text,
            ]);
            Ok(c)
        }
        #[cfg(target_os = "macos")]
        HostAction::OpenApplication(crate::compile::OpenTarget::BundleId(id)) => {
            let mut c = Command::new("/usr/bin/open");
            c.args(["-b", id]);
            Ok(c)
        }
        #[cfg(target_os = "macos")]
        HostAction::OpenApplication(crate::compile::OpenTarget::Path(path)) => {
            let mut c = Command::new("/usr/bin/open");
            c.args(["--", path]);
            Ok(c)
        }
        #[cfg(target_os = "macos")]
        HostAction::SleepSystem { delay_ms } => {
            let mut c = Command::new("/bin/sh");
            c.args([
                "-c",
                &format!(
                    "sleep {}; /usr/bin/pmset sleepnow",
                    *delay_ms as f64 / 1000.0
                ),
            ]);
            Ok(c)
        }
        #[cfg(not(target_os = "macos"))]
        HostAction::Notification { .. }
        | HostAction::OpenApplication(_)
        | HostAction::SleepSystem { .. } => Err("this action is only implemented on macOS".into()),
        HostAction::SelectInputSource(_) => Err(
            "select_input_source is not supported: switching input sources needs the main thread"
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openwindow_platform::KeyKind;
    use std::sync::atomic::AtomicUsize;

    /// Hands the handler to the test instead of installing an OS hook.
    #[derive(Default)]
    struct FakeBackend {
        handler: Mutex<Option<Box<dyn KeyHandler>>>,
        starts: AtomicUsize,
        refuse: AtomicBool,
    }

    struct Release(Arc<FakeBackend>);

    impl Drop for Release {
        fn drop(&mut self) {
            *lock(&self.0.handler) = None;
        }
    }

    struct Shared(Arc<FakeBackend>);

    impl KeyboardBackend for Shared {
        fn start(&self, handler: Box<dyn KeyHandler>) -> Result<KeyboardGuard, PlatformError> {
            if self.0.refuse.load(Ordering::SeqCst) {
                return Err(PlatformError::PermissionDenied("Accessibility"));
            }
            self.0.starts.fetch_add(1, Ordering::SeqCst);
            *lock(&self.0.handler) = Some(handler);
            Ok(KeyboardGuard::new(Release(Arc::clone(&self.0))))
        }
    }

    fn service(dir: &std::path::Path) -> (KeyboardService, Arc<FakeBackend>) {
        let backend = Arc::new(FakeBackend::default());
        let svc = KeyboardService::with_backend(
            dir.join("keyboard.json"),
            Arc::new(Shared(Arc::clone(&backend))),
        );
        (svc, backend)
    }

    fn call(svc: &KeyboardService, method: &str, params: Value) -> Result<Value, String> {
        svc.handle(method, &params).expect("keyboard method")
    }

    fn press(backend: &FakeBackend, key: &str, down: bool, at: u64) -> Handled {
        let key = parse_key(KeyKind::Keyboard, key).unwrap();
        lock(&backend.handler)
            .as_mut()
            .expect("running")
            .input(InputEvent {
                key,
                down,
                repeat: false,
                keyboard_type: None,
                time_ms: at,
            })
    }

    #[test]
    fn starts_disabled_and_only_runs_after_enable() {
        let dir = tempfile::tempdir().unwrap();
        let (svc, backend) = service(dir.path());
        assert_eq!(backend.starts.load(Ordering::SeqCst), 0);
        let status = call(&svc, "keyboard.status", Value::Null).unwrap();
        assert_eq!(status["enabled"], false);
        assert_eq!(status["running"], false);
        call(&svc, "keyboard.enable", json!({"enabled": true})).unwrap();
        assert_eq!(backend.starts.load(Ordering::SeqCst), 1);
        assert_eq!(
            call(&svc, "keyboard.status", Value::Null).unwrap()["running"],
            true
        );
        call(&svc, "keyboard.enable", json!({"enabled": false})).unwrap();
        assert!(
            lock(&backend.handler).is_none(),
            "disabling drops the backend guard"
        );
        svc.shutdown();
    }

    #[test]
    fn simple_modification_remaps_live_events_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let (svc, backend) = service(dir.path());
        call(
            &svc,
            "keyboard.simple.set",
            json!({"from": {"key_code": "caps_lock"}, "to": [{"key_code": "left_control"}]}),
        )
        .unwrap();
        call(&svc, "keyboard.enable", json!({"enabled": true})).unwrap();
        let down = press(&backend, "caps_lock", true, 0);
        assert!(!down.pass);
        assert!(matches!(down.actions.as_slice(),
            [InputAction::Key { key, down: true, .. }] if key_name(*key) == "left_control"));
        // A key nothing remaps is delivered by the OS itself.
        assert!(press(&backend, "x", true, 10).pass);
        drop(svc);
        let (again, _) = service(dir.path());
        let list = call(&again, "keyboard.simple.list", Value::Null).unwrap();
        assert_eq!(
            list["simple_modifications"].as_array().map(Vec::len),
            Some(1)
        );
    }

    #[test]
    fn invalid_edit_is_rejected_and_leaves_the_config_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (svc, _) = service(dir.path());
        let rule =
            json!({"manipulators": [{"type": "basic", "from": {"key_code": "bogus"}, "to": []}]});
        let error = call(&svc, "keyboard.rules.add", json!({"rule": rule})).unwrap_err();
        assert!(error.contains("bogus"), "{error}");
        assert_eq!(
            call(&svc, "keyboard.rules.list", Value::Null).unwrap(),
            json!([])
        );
    }

    #[test]
    fn permission_failure_is_reported_and_retried_by_enable() {
        let dir = tempfile::tempdir().unwrap();
        let (svc, backend) = service(dir.path());
        backend.refuse.store(true, Ordering::SeqCst);
        let status = call(&svc, "keyboard.enable", json!({"enabled": true})).unwrap();
        assert_eq!(status["running"], false);
        assert_eq!(status["permission_ok"], false);
        backend.refuse.store(false, Ordering::SeqCst);
        let status = call(&svc, "keyboard.reload", Value::Null).unwrap();
        assert_eq!(status["running"], true);
    }

    #[test]
    fn import_accepts_karabiner_rule_sets_and_selects_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let (svc, _) = service(dir.path());
        let set = json!({"title": "t", "rules": [
            {"description": "a", "manipulators": [{"type": "basic",
              "from": {"key_code": "a"}, "to": [{"key_code": "b"}]}]}]});
        let result = call(&svc, "keyboard.rules.import", json!({"json": set})).unwrap();
        assert_eq!(result["imported"], 1);
        call(
            &svc,
            "keyboard.profiles.add",
            json!({"name": "work", "copy_from": "Default profile"}),
        )
        .unwrap();
        call(&svc, "keyboard.profiles.select", json!({"name": "work"})).unwrap();
        let rules = call(&svc, "keyboard.rules.list", Value::Null).unwrap();
        assert_eq!(rules[0]["description"], "a");
        assert!(call(&svc, "keyboard.profiles.remove", json!({"name": "work"})).is_err());
    }

    #[test]
    fn simulate_runs_without_touching_the_os() {
        let dir = tempfile::tempdir().unwrap();
        let (svc, backend) = service(dir.path());
        let mut config = Config::default();
        config.selected_mut().unwrap().complex_modifications.rules = vec![json!({
            "manipulators": [{"type": "basic", "from": {"key_code": "caps_lock"},
              "to": [{"key_code": "left_control"}],
              "to_if_alone": [{"key_code": "escape"}]}]})];
        let result = call(
            &svc,
            "keyboard.simulate",
            json!({"config": config, "events": [
                {"key_code": "caps_lock", "down": true, "at": 0},
                {"key_code": "caps_lock", "down": false, "at": 100}]}),
        )
        .unwrap();
        let steps = result["steps"].as_array().unwrap();
        let last = steps.last().unwrap()["actions"].as_array().unwrap();
        assert!(last
            .iter()
            .any(|a| a["key"] == "escape" && a["down"] == true));
        assert_eq!(backend.starts.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn emergency_chord_disables_remapping_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let (svc, backend) = service(dir.path());
        call(&svc, "keyboard.enable", json!({"enabled": true})).unwrap();
        for key in ["left_shift", "right_shift", "left_control", "right_control"] {
            press(&backend, key, true, 0);
        }
        let ticks = lock(&backend.handler)
            .as_mut()
            .map(|h| h.tick(crate::EMERGENCY_HOLD_MS + 1))
            .unwrap();
        assert!(ticks
            .iter()
            .all(|a| matches!(a, InputAction::Key { down: false, .. })));
        svc.inner.poll();
        let status = call(&svc, "keyboard.status", Value::Null).unwrap();
        assert_eq!(status["enabled"], false);
        assert_eq!(status["running"], false);
        assert!(status["error"].as_str().unwrap().contains("emergency"));
        let (again, _) = service(dir.path());
        assert_eq!(
            call(&again, "keyboard.status", Value::Null).unwrap()["enabled"],
            false
        );
    }
}
