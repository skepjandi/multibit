//! `menubar.*` methods: a proxy to the `openwindow-menubar` helper process (macOS only).
//!
//! AppKit needs a main-thread run loop the daemon does not have, so the menu bar manager lives
//! in a small Objective-C++ helper (`menubar/`). This module forwards every `menubar.*` request
//! to the helper's unix socket (JSON lines, same framing as the daemon protocol) and supervises
//! the helper process: lazy start, restart with backoff, stop on daemon shutdown.
//!
//! Everything here is blocking std I/O; the daemon calls [`Module::handle`] on blocking threads.
//! The supervisor logic is portable across unix targets (so it is unit-tested on Linux CI too)
//! but only macOS ever uses it: every other OS gets [`unsupported_error`].

use super::Module;
use serde_json::Value;

const PREFIX: &str = "menubar.";

/// Returned for every `menubar.*` call on an OS without a menu bar.
pub fn unsupported_error() -> String {
    "menu bar management is only available on macOS".to_string()
}

pub fn is_menubar_method(method: &str) -> bool {
    method.starts_with(PREFIX)
}

pub struct Menubar {
    #[cfg(unix)]
    supervisor: std::sync::Arc<unix::Supervisor>,
}

impl Menubar {
    pub fn new() -> Self {
        Self::build()
    }

    #[cfg(unix)]
    fn build() -> Self {
        let supervisor = unix::Supervisor::system();
        // Unit tests construct services all the time; they must never launch a real helper
        // because of whatever `enabled` flag the developer's machine has persisted.
        if cfg!(target_os = "macos") && !cfg!(test) {
            unix::Supervisor::autostart_if_enabled(&supervisor);
        }
        Self { supervisor }
    }

    #[cfg(not(unix))]
    fn build() -> Self {
        Self {}
    }

    fn dispatch(&self, method: &str, params: &Value) -> Result<Value, String> {
        if !cfg!(target_os = "macos") {
            return Err(unsupported_error());
        }
        self.dispatch_supported(method, params)
    }

    #[cfg(unix)]
    fn dispatch_supported(&self, method: &str, params: &Value) -> Result<Value, String> {
        if method == "menubar.status" {
            return self.supervisor.status();
        }
        self.supervisor.forward(method, params)
    }

    #[cfg(not(unix))]
    fn dispatch_supported(&self, _method: &str, _params: &Value) -> Result<Value, String> {
        Err(unsupported_error())
    }
}

impl Default for Menubar {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Menubar {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        is_menubar_method(method).then(|| self.dispatch(method, params))
    }

    /// Stops the helper this daemon started (never one it did not start).
    fn shutdown(&self) {
        #[cfg(unix)]
        self.supervisor.shutdown();
    }
}

#[cfg(unix)]
mod unix {
    use crate::ipc::{self, Endpoint};
    use crate::protocol::{Request, Response};
    use serde_json::{json, Value};
    use std::ffi::{OsStr, OsString};
    use std::io::{self, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    pub const HELPER_NAME: &str = "openwindow-menubar";
    const SOCKET_ENV: &str = "OPENWINDOW_MENUBAR_SOCKET";
    const DATA_DIR_ENV: &str = "OPENWINDOW_MENUBAR_DATA_DIR";
    const BIN_ENV: &str = "OPENWINDOW_MENUBAR_BIN";
    const SETTINGS_FILE: &str = "menubar.json";
    const PID_FILE: &str = "menubar.pid";

    const DEFAULT_TIMEOUT: Duration = Duration::from_secs(8);
    /// Moving an item replays a synthesized drag; capturing an image needs ScreenCaptureKit.
    const SLOW_TIMEOUT: Duration = Duration::from_secs(20);
    const STATUS_TIMEOUT: Duration = Duration::from_secs(3);

    pub const MAX_RAPID_CRASHES: u32 = 5;
    /// A helper that survives this long is considered healthy again.
    const RAPID_UPTIME: Duration = Duration::from_secs(30);
    const BACKOFF_BASE: Duration = Duration::from_secs(1);
    const BACKOFF_CAP: Duration = Duration::from_secs(30);

    pub fn call_timeout(method: &str) -> Duration {
        match method {
            "menubar.move" | "menubar.item_image" => SLOW_TIMEOUT,
            _ => DEFAULT_TIMEOUT,
        }
    }

    // ---- socket client -------------------------------------------------------------------

    #[derive(Debug, PartialEq)]
    pub enum CallError {
        /// Nothing is listening: the helper is not running.
        Unreachable(String),
        Timeout,
        Failed(String),
    }

    pub type Reply = Result<Value, String>;

    pub trait HelperClient: Send + Sync {
        fn is_alive(&self) -> bool;
        fn call(&self, method: &str, params: &Value, timeout: Duration)
            -> Result<Reply, CallError>;
    }

    pub struct SocketClient {
        path: PathBuf,
        next_id: AtomicU64,
    }

    impl SocketClient {
        pub fn new(path: PathBuf) -> Self {
            Self {
                path,
                next_id: AtomicU64::new(1),
            }
        }
    }

    impl HelperClient for SocketClient {
        fn is_alive(&self) -> bool {
            UnixStream::connect(&self.path).is_ok()
        }

        fn call(
            &self,
            method: &str,
            params: &Value,
            timeout: Duration,
        ) -> Result<Reply, CallError> {
            let mut stream = UnixStream::connect(&self.path)
                .map_err(|e| CallError::Unreachable(format!("{}: {e}", self.path.display())))?;
            let deadline = Instant::now() + timeout;
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let params = match params {
                Value::Null => json!({}),
                other => other.clone(),
            };
            let request = Request {
                id,
                method: method.to_string(),
                params,
            };
            let mut line = serde_json::to_vec(&request).map_err(|e| failed(&e))?;
            line.push(b'\n');
            stream
                .set_write_timeout(Some(timeout))
                .and_then(|()| stream.write_all(&line))
                .map_err(map_io)?;
            read_reply(&mut stream, id, deadline)
        }
    }

    fn failed(error: &dyn std::fmt::Display) -> CallError {
        CallError::Failed(error.to_string())
    }

    fn map_io(error: io::Error) -> CallError {
        match error.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => CallError::Timeout,
            _ => CallError::Failed(format!("menu bar helper connection failed: {error}")),
        }
    }

    /// Read lines until the reply carrying `id` arrives; replies for other ids are skipped.
    fn read_reply(stream: &mut UnixStream, id: u64, deadline: Instant) -> Result<Reply, CallError> {
        let mut buffer: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buffer.drain(..=end).collect();
                let response: Response = serde_json::from_slice(&line[..end])
                    .map_err(|e| CallError::Failed(format!("invalid reply from helper: {e}")))?;
                if response.id == id {
                    return Ok(match response.error {
                        Some(error) => Err(error),
                        None => Ok(response.result.unwrap_or(Value::Null)),
                    });
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(CallError::Timeout);
            }
            // macOS rejects setsockopt (EINVAL) once the peer has closed its end; reads on such a
            // socket never block (buffered data, then EOF), so the timeout is not needed.
            match stream.set_read_timeout(Some(remaining)) {
                Err(e) if e.kind() != io::ErrorKind::InvalidInput => return Err(map_io(e)),
                _ => {}
            }
            match stream.read(&mut chunk) {
                Ok(0) => return Err(CallError::Failed(
                    "menu bar helper closed the connection without replying (it may have crashed)"
                        .into(),
                )),
                Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(map_io(e)),
            }
        }
    }

    // ---- processes -----------------------------------------------------------------------

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Signal {
        Term,
        Kill,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Exit {
        pub success: bool,
        pub description: String,
    }

    pub trait Child: Send {
        fn pid(&self) -> u32;
        /// `Some` once the process has exited (and is reaped).
        fn try_wait(&mut self) -> io::Result<Option<Exit>>;
        fn signal(&mut self, signal: Signal);
    }

    pub trait Launcher: Send + Sync {
        fn spawn(&self, binary: &Path) -> io::Result<Box<dyn Child>>;
        /// Whether `pid` is alive and is an `openwindow-menubar` process.
        fn is_helper_pid(&self, pid: u32) -> bool;
        fn signal_pid(&self, pid: u32, signal: Signal);
    }

    pub struct SystemLauncher;

    struct SystemChild(std::process::Child);

    fn send_signal(pid: u32, signal: Signal) {
        let sig = match signal {
            Signal::Term => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
        };
        // SAFETY: kill(2) takes plain integers; an already-dead pid just yields ESRCH.
        unsafe { libc::kill(pid as libc::pid_t, sig) };
    }

    impl Child for SystemChild {
        fn pid(&self) -> u32 {
            self.0.id()
        }

        fn try_wait(&mut self) -> io::Result<Option<Exit>> {
            Ok(self.0.try_wait()?.map(|status| Exit {
                success: status.success(),
                description: status.to_string(),
            }))
        }

        fn signal(&mut self, signal: Signal) {
            send_signal(self.0.id(), signal);
        }
    }

    impl Launcher for SystemLauncher {
        fn spawn(&self, binary: &Path) -> io::Result<Box<dyn Child>> {
            let mut command = Command::new(binary);
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::inherit());
            // SAFETY: only async-signal-safe setsid(2) runs between fork and exec. A new session
            // detaches the helper from the daemon's controlling terminal (no SIGHUP, no ^C).
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            Ok(Box::new(SystemChild(command.spawn()?)))
        }

        fn is_helper_pid(&self, pid: u32) -> bool {
            // SAFETY: signal 0 only checks existence.
            if unsafe { libc::kill(pid as libc::pid_t, 0) } != 0 {
                return false;
            }
            let output = Command::new("ps")
                .args(["-p", &pid.to_string(), "-o", "comm="])
                .output();
            let Ok(output) = output else { return false };
            let text = String::from_utf8_lossy(&output.stdout);
            let name = Path::new(text.trim())
                .file_name()
                .and_then(OsStr::to_str)
                .unwrap_or("");
            // Linux truncates comm to 15 bytes.
            name.len() >= 15 && HELPER_NAME.starts_with(name)
        }

        fn signal_pid(&self, pid: u32, signal: Signal) {
            send_signal(pid, signal);
        }
    }

    // ---- crash policy --------------------------------------------------------------------

    #[derive(Debug, PartialEq, Eq)]
    pub enum CrashAction {
        RestartAfter(Duration),
        GiveUp,
    }

    #[derive(Default)]
    pub struct CrashTracker {
        rapid: u32,
    }

    impl CrashTracker {
        /// Record a crash of a helper that had been up for `uptime`. Backoff doubles from 1 s
        /// (1, 2, 4, 8 ...) up to a cap; the 5th rapid crash in a row gives up.
        pub fn on_crash(&mut self, uptime: Duration) -> CrashAction {
            if uptime >= RAPID_UPTIME {
                self.rapid = 0;
            }
            self.rapid += 1;
            if self.rapid >= MAX_RAPID_CRASHES {
                return CrashAction::GiveUp;
            }
            let delay = BACKOFF_BASE * 2u32.pow(self.rapid - 1);
            CrashAction::RestartAfter(delay.min(BACKOFF_CAP))
        }
    }

    // ---- locations -----------------------------------------------------------------------

    /// Where the helper's socket is: the env override, else next to the daemon's socket.
    pub fn resolve_socket_path(override_path: Option<OsString>, endpoint: Endpoint) -> PathBuf {
        if let Some(path) = override_path.filter(|p| !p.is_empty()) {
            return PathBuf::from(path);
        }
        match endpoint {
            Endpoint::Path(path) => Path::new(&path).with_file_name("menubar.sock"),
            Endpoint::Namespaced(_) => std::env::temp_dir().join("openwindow").join("menubar.sock"),
        }
    }

    fn socket_path() -> PathBuf {
        resolve_socket_path(std::env::var_os(SOCKET_ENV), ipc::endpoint())
    }

    fn data_dir() -> PathBuf {
        match std::env::var_os(DATA_DIR_ENV).filter(|p| !p.is_empty()) {
            Some(dir) => PathBuf::from(dir),
            None => openwindow_config::data_dir(),
        }
    }

    /// Helper binary search order: `OPENWINDOW_MENUBAR_BIN`, next to the daemon executable, an
    /// app bundle's `../Resources`, then every `PATH` entry.
    pub fn helper_candidates(
        override_bin: Option<PathBuf>,
        exe_dir: Option<&Path>,
        path_var: Option<&OsStr>,
    ) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = override_bin.into_iter().collect();
        if let Some(dir) = exe_dir {
            found.push(dir.join(HELPER_NAME));
            found.push(dir.join("../Resources").join(HELPER_NAME));
        }
        if let Some(path) = path_var {
            found.extend(std::env::split_paths(path).map(|dir| dir.join(HELPER_NAME)));
        }
        found
    }

    pub fn locate_helper(
        candidates: &[PathBuf],
        is_file: impl Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        candidates.iter().find(|c| is_file(c)).cloned()
    }

    fn system_locator() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok();
        let candidates = helper_candidates(
            std::env::var_os(BIN_ENV)
                .filter(|p| !p.is_empty())
                .map(PathBuf::from),
            exe.as_deref().and_then(Path::parent),
            std::env::var_os("PATH").as_deref(),
        );
        locate_helper(&candidates, Path::is_file)
    }

    /// Only the `enabled` flag is read; the helper owns the rest of the settings schema.
    pub fn settings_enabled(dir: &Path) -> bool {
        std::fs::read_to_string(dir.join(SETTINGS_FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|v| v.get("enabled").and_then(Value::as_bool))
            .unwrap_or(false)
    }

    // ---- supervisor ----------------------------------------------------------------------

    #[derive(Clone, Copy)]
    pub struct Timing {
        /// How long to wait for a fresh helper to open its socket.
        pub ready_timeout: Duration,
        pub poll: Duration,
        /// SIGTERM grace before SIGKILL.
        pub stop_grace: Duration,
        /// How often the watchdog checks the child it started.
        pub watch_interval: Duration,
    }

    impl Default for Timing {
        fn default() -> Self {
            Self {
                ready_timeout: Duration::from_secs(3),
                poll: Duration::from_millis(50),
                stop_grace: Duration::from_secs(2),
                watch_interval: Duration::from_millis(500),
            }
        }
    }

    type Locator = Box<dyn Fn() -> Option<PathBuf> + Send + Sync>;

    struct Owned {
        child: Box<dyn Child>,
        started: Instant,
    }

    #[derive(Default)]
    struct State {
        child: Option<Owned>,
        tracker: CrashTracker,
        restart_at: Option<Instant>,
        gave_up: Option<String>,
        stale_checked: bool,
        watchdog: Option<JoinHandle<()>>,
    }

    pub struct Supervisor {
        client: Arc<dyn HelperClient>,
        launcher: Arc<dyn Launcher>,
        locator: Locator,
        pid_file: PathBuf,
        timing: Timing,
        state: Mutex<State>,
        stopping: Arc<AtomicBool>,
        /// Set once the first start attempt has run; until then calls go through
        /// `ensure_running` so a stale helper from a crashed daemon is dealt with first.
        settled: AtomicBool,
    }

    impl Supervisor {
        pub fn new(
            client: Arc<dyn HelperClient>,
            launcher: Arc<dyn Launcher>,
            locator: Locator,
            pid_file: PathBuf,
            timing: Timing,
        ) -> Arc<Self> {
            Arc::new(Self {
                client,
                launcher,
                locator,
                pid_file,
                timing,
                state: Mutex::new(State::default()),
                stopping: Arc::new(AtomicBool::new(false)),
                settled: AtomicBool::new(false),
            })
        }

        pub fn system() -> Arc<Self> {
            Self::new(
                Arc::new(SocketClient::new(socket_path())),
                Arc::new(SystemLauncher),
                Box::new(system_locator),
                data_dir().join(PID_FILE),
                Timing::default(),
            )
        }

        /// Start the helper in the background when the persisted `enabled` flag is true.
        pub fn autostart_if_enabled(me: &Arc<Self>) {
            if !settings_enabled(&data_dir()) {
                return;
            }
            let me = Arc::clone(me);
            let spawned = thread::Builder::new()
                .name("openwindow-menubar-start".into())
                .spawn(move || {
                    if let Err(error) = me.ensure_running() {
                        eprintln!("openwindowd: menu bar helper not started: {error}");
                    }
                });
            if let Err(error) = spawned {
                eprintln!("openwindowd: cannot start menu bar helper thread: {error}");
            }
        }

        fn lock(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(|p| p.into_inner())
        }

        // -- requests --

        pub fn forward(self: &Arc<Self>, method: &str, params: &Value) -> Result<Value, String> {
            let timeout = call_timeout(method);
            if self.settled.load(Ordering::Acquire) {
                match self.client.call(method, params, timeout) {
                    Err(CallError::Unreachable(_)) => {}
                    other => return reply_to_result(method, timeout, other),
                }
            }
            self.ensure_running()?;
            reply_to_result(method, timeout, self.client.call(method, params, timeout))
        }

        /// `menubar.status` never starts the helper: it reports that it is not running.
        pub fn status(&self) -> Result<Value, String> {
            let result = self
                .client
                .call("menubar.status", &Value::Null, STATUS_TIMEOUT);
            match result {
                Ok(Ok(mut status)) => {
                    if let Some(object) = status.as_object_mut() {
                        object.entry("supported").or_insert(json!(true));
                        object.entry("running").or_insert(json!(true));
                    }
                    Ok(status)
                }
                Err(CallError::Unreachable(_)) => Ok(self.down_status()),
                other => reply_to_result("menubar.status", STATUS_TIMEOUT, other),
            }
        }

        fn down_status(&self) -> Value {
            let helper = (self.locator)();
            let error = self.lock().gave_up.clone().or_else(|| {
                helper.is_none().then(|| {
                    format!(
                        "{HELPER_NAME} not found next to openwindowd, in ../Resources or on PATH"
                    )
                })
            });
            json!({
                "supported": true,
                "running": false,
                "helper_found": helper.is_some(),
                "error": error,
            })
        }

        // -- lifecycle --

        /// Make sure a helper answers on the socket, starting one if allowed.
        pub fn ensure_running(self: &Arc<Self>) -> Result<(), String> {
            if self.stopping.load(Ordering::Acquire) {
                return Err("openwindowd is shutting down".into());
            }
            let mut state = self.lock();
            if !state.stale_checked {
                self.reap_stale();
                state.stale_checked = true;
            }
            self.settled.store(true, Ordering::Release);
            if self.client.is_alive() {
                return Ok(());
            }
            if let Some(exit) = poll_exit(&mut state) {
                self.record_exit(&mut state, exit);
            }
            if let Some(message) = &state.gave_up {
                return Err(message.clone());
            }
            if state.child.is_some() {
                return self.wait_ready(&mut state);
            }
            if let Some(at) = state.restart_at {
                let left = at.saturating_duration_since(Instant::now());
                if !left.is_zero() {
                    return Err(format!(
                        "menu bar helper crashed; restarting in {}s",
                        left.as_secs() + 1
                    ));
                }
            }
            self.start_locked(&mut state)
        }

        fn start_locked(self: &Arc<Self>, state: &mut State) -> Result<(), String> {
            let binary = (self.locator)().ok_or_else(|| {
                format!(
                    "{HELPER_NAME} not found (looked next to openwindowd, in ../Resources and on PATH)"
                )
            })?;
            let child = self
                .launcher
                .spawn(&binary)
                .map_err(|e| format!("cannot start {}: {e}", binary.display()))?;
            self.write_pid_file(child.pid());
            state.restart_at = None;
            state.child = Some(Owned {
                child,
                started: Instant::now(),
            });
            self.start_watchdog(state);
            self.wait_ready(state)
        }

        fn wait_ready(&self, state: &mut State) -> Result<(), String> {
            let deadline = Instant::now() + self.timing.ready_timeout;
            loop {
                if self.client.is_alive() {
                    return Ok(());
                }
                if let Some(exit) = poll_exit(state) {
                    let message = self.record_exit(state, exit);
                    return Err(format!("menu bar helper exited during startup: {message}"));
                }
                if Instant::now() >= deadline {
                    break;
                }
                thread::sleep(self.timing.poll);
            }
            self.terminate_owned(state);
            let exit = Exit {
                success: false,
                description: "no socket after startup timeout".into(),
            };
            let message = self.record_exit(state, exit);
            Err(format!(
                "menu bar helper did not open its socket within {}s: {message}",
                self.timing.ready_timeout.as_secs()
            ))
        }

        /// Bookkeeping for a child that is gone. Returns a human-readable summary.
        fn record_exit(&self, state: &mut State, exit: Exit) -> String {
            let uptime = state
                .child
                .take()
                .map_or(Duration::ZERO, |owned| owned.started.elapsed());
            self.remove_pid_file();
            if exit.success {
                // A clean exit is the helper quitting on purpose: the next call starts it again.
                state.restart_at = None;
                return format!("exited ({})", exit.description);
            }
            let message = match state.tracker.on_crash(uptime) {
                CrashAction::RestartAfter(delay) => {
                    state.restart_at = Some(Instant::now() + delay);
                    format!(
                        "crashed ({}); restarting in {}s",
                        exit.description,
                        delay.as_secs()
                    )
                }
                CrashAction::GiveUp => {
                    let message = format!(
                        "menu bar helper crashed {MAX_RAPID_CRASHES} times in a row ({}); not restarting automatically, restart openwindowd to try again",
                        exit.description
                    );
                    state.restart_at = None;
                    state.gave_up = Some(message.clone());
                    message
                }
            };
            eprintln!("openwindowd: menu bar helper {message}");
            message
        }

        /// Restart a crashed helper once its backoff has elapsed.
        fn watch_tick(self: &Arc<Self>) {
            if self.stopping.load(Ordering::Acquire) {
                return;
            }
            let mut state = self.lock();
            if let Some(exit) = poll_exit(&mut state) {
                self.record_exit(&mut state, exit);
            }
            let due = state
                .restart_at
                .is_some_and(|at| Instant::now() >= at && state.child.is_none());
            if due && state.gave_up.is_none() {
                if let Err(error) = self.start_locked(&mut state) {
                    eprintln!("openwindowd: menu bar helper restart failed: {error}");
                }
            }
        }

        fn start_watchdog(self: &Arc<Self>, state: &mut State) {
            if state.watchdog.is_some() {
                return;
            }
            let weak = Arc::downgrade(self);
            let stopping = Arc::clone(&self.stopping);
            let interval = self.timing.watch_interval;
            let spawned = thread::Builder::new()
                .name("openwindow-menubar-watch".into())
                .spawn(move || loop {
                    sleep_unless(&stopping, interval);
                    let Some(supervisor) = weak.upgrade() else {
                        break;
                    };
                    if stopping.load(Ordering::Acquire) {
                        break;
                    }
                    supervisor.watch_tick();
                });
            match spawned {
                Ok(handle) => state.watchdog = Some(handle),
                Err(error) => eprintln!("openwindowd: cannot watch menu bar helper: {error}"),
            }
        }

        /// SIGTERM, then SIGKILL after the grace period. Only ever the child we spawned.
        fn terminate_owned(&self, state: &mut State) {
            let Some(owned) = state.child.as_mut() else {
                return;
            };
            owned.child.signal(Signal::Term);
            if wait_exit(owned.child.as_mut(), self.timing) {
                return;
            }
            owned.child.signal(Signal::Kill);
            wait_exit(owned.child.as_mut(), self.timing);
        }

        pub fn shutdown(&self) {
            self.stopping.store(true, Ordering::Release);
            let watchdog = self.lock().watchdog.take();
            if let Some(handle) = watchdog {
                let _ = handle.join();
            }
            let mut state = self.lock();
            self.terminate_owned(&mut state);
            state.child = None;
            self.remove_pid_file();
        }

        // -- stale helpers --

        /// A previous daemon that crashed leaves its helper (and pid file) behind: stop it.
        fn reap_stale(&self) {
            let pid = std::fs::read_to_string(&self.pid_file)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok());
            if let Some(pid) = pid.filter(|pid| self.launcher.is_helper_pid(*pid)) {
                self.launcher.signal_pid(pid, Signal::Term);
                if !self.wait_gone(pid) {
                    self.launcher.signal_pid(pid, Signal::Kill);
                    self.wait_gone(pid);
                }
            }
            self.remove_pid_file();
        }

        fn wait_gone(&self, pid: u32) -> bool {
            let deadline = Instant::now() + self.timing.stop_grace;
            while Instant::now() < deadline {
                if !self.launcher.is_helper_pid(pid) {
                    return true;
                }
                thread::sleep(self.timing.poll);
            }
            !self.launcher.is_helper_pid(pid)
        }

        fn write_pid_file(&self, pid: u32) {
            let written = self
                .pid_file
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&self.pid_file, pid.to_string()));
            if let Err(error) = written {
                eprintln!(
                    "openwindowd: cannot write {}: {error}",
                    self.pid_file.display()
                );
            }
        }

        fn remove_pid_file(&self) {
            let _ = std::fs::remove_file(&self.pid_file);
        }
    }

    fn poll_exit(state: &mut State) -> Option<Exit> {
        let owned = state.child.as_mut()?;
        match owned.child.try_wait() {
            Ok(exit) => exit,
            Err(error) => Some(Exit {
                success: false,
                description: format!("wait failed: {error}"),
            }),
        }
    }

    /// Wait up to the grace period for `child` to exit.
    fn wait_exit(child: &mut dyn Child, timing: Timing) -> bool {
        let deadline = Instant::now() + timing.stop_grace;
        loop {
            if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(timing.poll.min(Duration::from_millis(20)));
        }
    }

    fn sleep_unless(stop: &AtomicBool, total: Duration) {
        let slice = Duration::from_millis(25);
        let mut slept = Duration::ZERO;
        while slept < total && !stop.load(Ordering::Acquire) {
            thread::sleep(slice);
            slept += slice;
        }
    }

    fn reply_to_result(
        method: &str,
        timeout: Duration,
        result: Result<Reply, CallError>,
    ) -> Result<Value, String> {
        match result {
            Ok(reply) => reply,
            Err(CallError::Timeout) => Err(format!(
                "menu bar helper did not answer {method} within {}s",
                timeout.as_secs()
            )),
            Err(CallError::Unreachable(why)) => {
                Err(format!("menu bar helper is not reachable: {why}"))
            }
            Err(CallError::Failed(message)) => Err(message),
        }
    }

    #[cfg(test)]
    pub(super) mod tests;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_error_text_is_the_contract_string() {
        assert_eq!(
            unsupported_error(),
            "menu bar management is only available on macOS"
        );
    }

    #[test]
    fn only_the_menubar_namespace_is_handled() {
        let module = Menubar::new();
        assert!(module.handle("windows.list", &Value::Null).is_none());
        assert!(module.handle("menubarx.status", &Value::Null).is_none());
        assert!(is_menubar_method("menubar.status"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn every_method_is_unsupported_off_macos() {
        let module = Menubar::new();
        for method in ["menubar.status", "menubar.toggle", "menubar.items"] {
            let result = module.handle(method, &Value::Null).unwrap();
            assert_eq!(result, Err(unsupported_error()));
        }
    }

    /// A `[hotkeys]` entry bound to `menubar.toggle` is accepted by config validation and, when
    /// the chord fires, reaches the helper through `Service::handle` with its params intact.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_menubar_hotkey_dispatches_through_the_service_to_the_helper() {
        use crate::Service;
        use openwindow_platform::{
            Chord, HotkeyBackend, HotkeyBinding, HotkeyCallback, HotkeyGuard, PlatformError,
            UnsupportedBackend,
        };
        use std::sync::{Arc, Mutex};

        type Captured = Arc<Mutex<Option<(Vec<HotkeyBinding>, HotkeyCallback)>>>;
        struct Fake(Captured);
        impl HotkeyBackend for Fake {
            fn register(
                &self,
                bindings: Vec<HotkeyBinding>,
                on_trigger: HotkeyCallback,
            ) -> Result<HotkeyGuard, PlatformError> {
                *self.0.lock().unwrap() = Some((bindings, on_trigger));
                Ok(HotkeyGuard::new(()))
            }
        }

        let helper = unix::tests::FakeServer::start(|r| {
            vec![unix::tests::ok_line(
                r.id,
                serde_json::json!({ "expanded": true }),
            )]
        });
        // Only this test sets the variable; it keeps the call away from a real helper.
        std::env::set_var("OPENWINDOW_MENUBAR_SOCKET", &helper.path);

        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        std::fs::write(
            &config,
            "[hotkeys]\n\"alt+shift+m\" = { method = \"menubar.toggle\", params = { section = \"hidden\" } }\n",
        )
        .unwrap();
        let service = Arc::new(Service::with_config_file(
            Box::new(UnsupportedBackend("test")),
            Some(config),
        ));
        assert_eq!(service.config_error(), None);
        let captured: Captured = Arc::default();
        service.start_hotkeys(Box::new(Fake(Arc::clone(&captured))));

        let guard = captured.lock().unwrap();
        let (bindings, callback) = guard.as_ref().unwrap();
        let id = bindings
            .iter()
            .find(|b| b.chord == Chord::parse("alt+shift+m").unwrap())
            .unwrap()
            .id;
        callback(id);

        let seen = helper.requests();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].method, "menubar.toggle");
        assert_eq!(seen[0].params, serde_json::json!({ "section": "hidden" }));
    }
}
