//! `awake.*` methods and the worker thread that keeps the machine awake.
//!
//! One worker ticks once a second (and immediately after any change): it reads the probes the
//! current triggers and session need, runs the [`Engine`], and applies the result to the OS.
//! Request handlers only edit state and wake the worker, so a slow probe never blocks them.

use crate::drive_alive::Runner;
use crate::engine::{Decision, EndReason, Engine};
use crate::env::{Environment, Needs, Probe};
use crate::eval::same_app;
use crate::platform::{self, Backends};
use crate::probe::SystemProbe;
use crate::spec::{
    parse_local_time, Mode, SessionSpec, Settings, Trigger, TriggerPatch, MAX_SESSION_SECS,
    MAX_TRIGGERS,
};
use crate::store::{Persisted, Store};
use chrono::{DateTime, Duration as ChronoDuration, Local, TimeZone};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

const TICK: Duration = Duration::from_secs(1);
const INHIBIT_RETRY_MS: u64 = 30_000;
const IDLE_POLL_MS: u64 = 5_000;
/// Input newer than this means the user is back and the screen saver may fire again later.
const ACTIVE_IDLE_SECS: u64 = 5;

pub type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

fn system_clock() -> Clock {
    Box::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    })
}

#[derive(Default)]
struct ClosedState {
    attempted: bool,
    active: bool,
    error: Option<String>,
}

#[derive(Default)]
struct ScreensaverState {
    launched: bool,
    idle_secs: Option<u64>,
    error: Option<String>,
    last_poll_ms: u64,
}

struct State {
    engine: Engine,
    settings: Settings,
    triggers: Vec<Trigger>,
    next_id: u64,
    store_error: Option<String>,
    decision: Decision,
    backends: Backends,
    availability: Result<(), String>,
    inhibit_applied: (bool, bool),
    inhibit_retry_ms: u64,
    backend_error: Option<String>,
    closed: ClosedState,
    screensaver: ScreensaverState,
    drive: Runner,
    /// Bumped by every edit; a tick that planned against an older value discards its result.
    generation: u64,
}

struct Shared {
    state: Mutex<State>,
    probe: Mutex<Box<dyn Probe>>,
    wake: (Mutex<()>, Condvar),
    stop: AtomicBool,
    clock: Clock,
    store: Store,
    download_dir: PathBuf,
}

pub struct AwakeService {
    shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl AwakeService {
    pub fn new() -> Self {
        Self::with_parts(
            openwindow_config::data_dir(),
            openwindow_config::default_downloads_dir(),
            platform::system(),
            Box::new(SystemProbe::new()),
            system_clock(),
            true,
        )
    }

    /// Everything injectable. `spawn_worker: false` leaves ticking to the caller ([`tick`]).
    ///
    /// [`tick`]: Self::tick
    pub fn with_parts(
        data_dir: PathBuf,
        download_dir: PathBuf,
        backends: Backends,
        probe: Box<dyn Probe>,
        clock: Clock,
        spawn_worker: bool,
    ) -> Self {
        let store = Store::new(data_dir);
        let (persisted, store_error) = store.load();
        let availability = backends.inhibitor.availability();
        let mut state = State {
            engine: Engine::default(),
            settings: persisted.settings,
            triggers: persisted.triggers,
            next_id: persisted.next_id,
            store_error,
            decision: Decision::default(),
            backends,
            availability,
            inhibit_applied: (false, false),
            inhibit_retry_ms: 0,
            backend_error: None,
            closed: ClosedState::default(),
            screensaver: ScreensaverState::default(),
            drive: Runner::default(),
            generation: 0,
        };
        if state.settings.start_on_launch && state.availability.is_ok() {
            let now = clock();
            match resolve(state.settings.default_session.clone(), now) {
                Ok(spec) => state.engine.start(spec, now),
                Err(e) => state.backend_error = Some(format!("start_on_launch: {e}")),
            }
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            probe: Mutex::new(probe),
            wake: (Mutex::new(()), Condvar::new()),
            stop: AtomicBool::new(false),
            clock,
            store,
            download_dir,
        });
        let worker = spawn_worker.then(|| {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("openwindow-awake".into())
                .spawn(move || run_worker(&shared))
                .ok()
        });
        Self {
            shared,
            worker: Mutex::new(worker.flatten()),
        }
    }

    /// One evaluation round: probe, decide, apply.
    pub fn tick(&self) {
        self.shared.tick();
    }

    /// `None` when `method` is not in the `awake.` namespace.
    pub fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        let shared = &self.shared;
        Some(match method {
            "awake.status" => shared.status(),
            "awake.start" => shared.start(params),
            "awake.end" => shared.end(),
            "awake.toggle" => shared.toggle(params),
            "awake.settings.get" => shared.settings_get(),
            "awake.settings.set" => shared.settings_set(params),
            "awake.triggers.list" => shared.triggers_list(),
            "awake.triggers.add" => shared.triggers_add(params),
            "awake.triggers.update" => shared.triggers_update(params),
            "awake.triggers.remove" => shared.triggers_remove(params),
            "awake.environment" => shared.environment(),
            _ => return None,
        })
    }

    /// Stop the worker and release every power request. Idempotent.
    pub fn shutdown(&self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.wake();
        if let Some(worker) = lock(&self.worker).take() {
            let _ = worker.join();
        }
        let mut state = lock(&self.shared.state);
        let _ = state.backends.inhibitor.apply(false, false);
        if state.closed.active {
            let _ = state.backends.closed_display.apply(false);
            state.closed.active = false;
        }
    }
}

impl Default for AwakeService {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AwakeService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_worker(shared: &Shared) {
    while !shared.stop.load(Ordering::Acquire) {
        shared.tick();
        let (mutex, condvar) = &shared.wake;
        let guard = lock(mutex);
        let _ = condvar.wait_timeout(guard, TICK);
    }
}

// ---- Session resolution -----------------------------------------------------------------

/// Turn a requested spec into the stored form: `local_time` becomes an absolute `until_ms`.
fn resolve(spec: SessionSpec, now_ms: u64) -> Result<SessionSpec, String> {
    let Mode::Until {
        until_ms,
        local_time,
    } = &spec.mode
    else {
        return Ok(spec);
    };
    let target = match (until_ms, local_time) {
        (Some(ms), _) => *ms,
        (None, Some(text)) => {
            let (hour, minute) = parse_local_time(text)?;
            let now = i64::try_from(now_ms)
                .ok()
                .and_then(|ms| Local.timestamp_millis_opt(ms).single())
                .ok_or("the system clock is out of range")?;
            next_local_occurrence(now, hour, minute)
                .ok_or_else(|| format!("{text} does not exist today (daylight saving change)"))?
        }
        (None, None) => return Err("mode until needs until_ms or local_time".into()),
    };
    if target <= now_ms {
        return Err("the end time is in the past".into());
    }
    if target - now_ms > MAX_SESSION_SECS * 1000 {
        return Err(format!(
            "sessions can last at most {MAX_SESSION_SECS} seconds"
        ));
    }
    Ok(SessionSpec {
        mode: Mode::Until {
            until_ms: Some(target),
            local_time: None,
        },
        ..spec
    })
}

/// The next time the local clock reads `hour:minute` strictly after `now`, as Unix ms.
fn next_local_occurrence(now: DateTime<Local>, hour: u32, minute: u32) -> Option<u64> {
    let today = now.date_naive().and_hms_opt(hour, minute, 0)?;
    let mut target = Local.from_local_datetime(&today).earliest()?;
    if target <= now {
        target = Local
            .from_local_datetime(&(today + ChronoDuration::days(1)))
            .earliest()?;
    }
    u64::try_from(target.timestamp_millis()).ok()
}

fn params_empty(params: &Value) -> bool {
    match params {
        Value::Null => true,
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

// ---- Handlers ---------------------------------------------------------------------------

impl Shared {
    fn wake(&self) {
        self.wake.1.notify_all();
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    fn requested_spec(&self, params: &Value) -> Result<SessionSpec, String> {
        let spec = if params_empty(params) {
            lock(&self.state).settings.default_session.clone()
        } else {
            SessionSpec::from_value(params)?
        };
        resolve(spec, self.now())
    }

    fn start(&self, params: &Value) -> Result<Value, String> {
        let spec = self.requested_spec(params)?;
        if let Err(reason) = &lock(&self.state).availability {
            return Err(reason.clone());
        }
        if let Mode::WhileApp { app } = &spec.mode {
            self.require_app_running(app)?;
        }
        {
            let mut state = lock(&self.state);
            state.engine.start(spec, self.now());
            state.generation += 1;
        }
        self.wake();
        self.status()
    }

    fn require_app_running(&self, app: &str) -> Result<(), String> {
        let needs = Needs {
            apps: true,
            ..Needs::default()
        };
        let env = lock(&self.probe).read(needs, &[]);
        if let Some(reason) = env.unsupported.get("apps") {
            return Err(format!("cannot list running apps: {reason}"));
        }
        if env.apps.iter().any(|a| same_app(a, app)) {
            Ok(())
        } else {
            Err(format!("app not running: {app}"))
        }
    }

    fn end(&self) -> Result<Value, String> {
        {
            let mut state = lock(&self.state);
            state.engine.end(EndReason::User, self.now(), None);
            state.generation += 1;
        }
        self.wake();
        self.status()
    }

    fn toggle(&self, params: &Value) -> Result<Value, String> {
        if lock(&self.state).engine.manual().is_some() {
            self.end()
        } else {
            self.start(params)
        }
    }

    fn status(&self) -> Result<Value, String> {
        let now = self.now();
        let state = lock(&self.state);
        let manual = state.engine.manual().map(|m| {
            json!({
                "spec": m.spec,
                "started_ms": m.started_ms,
                "ends_ms": m.ends_ms,
                "remaining_secs": m.ends_ms.map(|end| end.saturating_sub(now).div_ceil(1000)),
            })
        });
        let triggers_active: Vec<u64> = state
            .decision
            .triggers
            .iter()
            .filter(|t| t.active)
            .map(|t| t.id)
            .collect();
        let drive = state.drive.report();
        let (supported, backend_error) = match &state.availability {
            Err(reason) => (false, Some(reason.clone())),
            Ok(()) => (true, state.backend_error.clone()),
        };
        Ok(json!({
            "supported": supported,
            "backend_error": backend_error,
            "active": manual.is_some() || !triggers_active.is_empty(),
            "manual": manual,
            "triggers_active": triggers_active,
            "display_awake": state.inhibit_applied.1,
            "closed_display": {
                "requested": state.settings.closed_display,
                "active": state.closed.active,
                "error": state.closed.error,
            },
            "screensaver": {
                "enabled": state.settings.screensaver_after_mins.is_some(),
                "idle_secs": state.screensaver.idle_secs,
                "launched": state.screensaver.launched,
                "error": state.screensaver.error,
            },
            "drive_alive": {
                "enabled": state.settings.drive_alive.enabled,
                "last_ms": drive.last_ms,
                "error": drive.error,
            },
            "last_end": state.engine.last_end(),
            "settings_error": state.store_error,
            "now_ms": now,
        }))
    }

    fn settings_get(&self) -> Result<Value, String> {
        to_value(&lock(&self.state).settings)
    }

    fn settings_set(&self, params: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        let settings = state.settings.merged(params)?;
        let persisted = Persisted {
            settings,
            triggers: state.triggers.clone(),
            next_id: state.next_id,
        };
        self.commit(&mut state, persisted)?;
        drop(state);
        self.wake();
        self.settings_get()
    }

    /// Save first, then adopt: a failed write leaves memory and disk in agreement.
    fn commit(&self, state: &mut State, persisted: Persisted) -> Result<(), String> {
        self.store.save(&persisted).map_err(|e| e.to_string())?;
        state.settings = persisted.settings;
        state.triggers = persisted.triggers;
        state.next_id = persisted.next_id;
        state.store_error = None;
        state.generation += 1;
        Ok(())
    }

    fn trigger_json(state: &State, trigger: &Trigger) -> Result<Value, String> {
        let mut value = to_value(trigger)?;
        let live = state.decision.triggers.iter().find(|t| t.id == trigger.id);
        if let Some(object) = value.as_object_mut() {
            object.insert("active".into(), json!(live.is_some_and(|t| t.active)));
            object.insert("error".into(), json!(live.and_then(|t| t.error.clone())));
        }
        Ok(value)
    }

    fn triggers_list(&self) -> Result<Value, String> {
        let state = lock(&self.state);
        state
            .triggers
            .iter()
            .map(|t| Self::trigger_json(&state, t))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array)
    }

    fn triggers_add(&self, params: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        if state.triggers.len() >= MAX_TRIGGERS {
            return Err(format!("at most {MAX_TRIGGERS} triggers"));
        }
        let trigger = TriggerPatch::from_params(params, false)?.into_new_trigger(state.next_id)?;
        let mut triggers = state.triggers.clone();
        triggers.push(trigger.clone());
        let persisted = Persisted {
            settings: state.settings.clone(),
            triggers,
            next_id: state.next_id + 1,
        };
        self.commit(&mut state, persisted)?;
        let value = Self::trigger_json(&state, &trigger);
        drop(state);
        self.wake();
        value
    }

    fn triggers_update(&self, params: &Value) -> Result<Value, String> {
        let id = trigger_id(params)?;
        let patch = TriggerPatch::from_params(params, true)?;
        let mut state = lock(&self.state);
        let mut triggers = state.triggers.clone();
        let trigger = triggers
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("unknown trigger {id}"))?;
        patch.apply(trigger);
        let updated = trigger.clone();
        let persisted = Persisted {
            settings: state.settings.clone(),
            triggers,
            next_id: state.next_id,
        };
        self.commit(&mut state, persisted)?;
        let value = Self::trigger_json(&state, &updated);
        drop(state);
        self.wake();
        value
    }

    fn triggers_remove(&self, params: &Value) -> Result<Value, String> {
        let id = trigger_id(params)?;
        let mut state = lock(&self.state);
        if !state.triggers.iter().any(|t| t.id == id) {
            return Err(format!("unknown trigger {id}"));
        }
        let persisted = Persisted {
            settings: state.settings.clone(),
            triggers: state
                .triggers
                .iter()
                .filter(|t| t.id != id)
                .cloned()
                .collect(),
            next_id: state.next_id,
        };
        self.commit(&mut state, persisted)?;
        drop(state);
        self.wake();
        Ok(json!({"id": id, "removed": true}))
    }

    fn environment(&self) -> Result<Value, String> {
        let env = lock(&self.probe).read(Needs::all(), std::slice::from_ref(&self.download_dir));
        let mut value = to_value(&env)?;
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "download_dir".into(),
                json!(self.download_dir.display().to_string()),
            );
        }
        Ok(value)
    }

    // ---- Worker side --------------------------------------------------------------------

    fn tick(&self) {
        let (needs, dirs, generation) = {
            let state = lock(&self.state);
            let (needs, dirs) =
                state
                    .engine
                    .needs(&state.triggers, &state.settings, &self.download_dir);
            (needs, dirs, state.generation)
        };
        // Probes run without the state lock so requests stay responsive during slow ones.
        let env = if needs == Needs::default() {
            Environment::default()
        } else {
            lock(&self.probe).read(needs, &dirs)
        };
        let mut state = lock(&self.state);
        if state.generation != generation {
            return;
        }
        state.apply(self.now(), &env, &self.download_dir);
    }
}

fn trigger_id(params: &Value) -> Result<u64, String> {
    params
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| "params.id must be a trigger id".to_string())
}

fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

impl State {
    fn apply(&mut self, now_ms: u64, env: &Environment, download_dir: &std::path::Path) {
        self.decision = self
            .engine
            .tick(now_ms, env, &self.triggers, &self.settings, download_dir);
        let keep = self.decision.keep_awake && self.availability.is_ok();
        self.apply_inhibitor(now_ms, (keep, keep && self.decision.display));
        self.apply_closed_display(keep && self.settings.closed_display);
        self.apply_screensaver(now_ms, keep);
        if keep && self.settings.drive_alive.enabled {
            let drive = &self.settings.drive_alive;
            self.drive.tick(
                &drive.volumes,
                Duration::from_secs(drive.interval_secs),
                now_ms,
            );
        }
    }

    fn apply_inhibitor(&mut self, now_ms: u64, want: (bool, bool)) {
        if self.inhibit_applied == want || now_ms < self.inhibit_retry_ms {
            return;
        }
        match self.backends.inhibitor.apply(want.0, want.1) {
            Ok(()) => {
                self.inhibit_applied = want;
                self.backend_error = None;
            }
            Err(error) => {
                self.backend_error = Some(error);
                self.inhibit_retry_ms = now_ms + INHIBIT_RETRY_MS;
            }
        }
    }

    /// Attempted once per change: a refusal (no root for `pmset`) is reported, not retried
    /// every second.
    fn apply_closed_display(&mut self, want: bool) {
        if self.closed.attempted == want {
            return;
        }
        self.closed.attempted = want;
        match self.backends.closed_display.apply(want) {
            Ok(()) => {
                self.closed.active = want;
                self.closed.error = None;
            }
            Err(error) => {
                self.closed.active = false;
                self.closed.error = want.then_some(error);
            }
        }
    }

    fn apply_screensaver(&mut self, now_ms: u64, keep: bool) {
        let Some(minutes) = self.settings.screensaver_after_mins.filter(|_| keep) else {
            self.screensaver = ScreensaverState::default();
            return;
        };
        if now_ms.saturating_sub(self.screensaver.last_poll_ms) < IDLE_POLL_MS {
            return;
        }
        self.screensaver.last_poll_ms = now_ms;
        match self.backends.idle.idle_secs() {
            Err(error) => self.screensaver.error = Some(error),
            Ok(idle) => {
                self.screensaver.error = None;
                self.screensaver.idle_secs = Some(idle);
                if idle < ACTIVE_IDLE_SECS {
                    self.screensaver.launched = false;
                } else if idle >= u64::from(minutes) * 60 && !self.screensaver.launched {
                    self.screensaver.launched = true;
                    if let Err(error) = self.backends.idle.start_screensaver() {
                        self.screensaver.error = Some(error);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
