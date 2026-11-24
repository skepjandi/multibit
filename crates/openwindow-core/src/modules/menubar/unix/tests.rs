//! Forwarding tests run against a fake helper server on a unix socket in a tempdir; supervisor
//! tests run against a fake launcher, so no real process is ever started.

use super::*;
use std::os::unix::net::UnixListener;
use std::sync::atomic::AtomicUsize;

type Behavior = Arc<dyn Fn(&Request) -> Vec<String> + Send + Sync>;

pub(crate) fn ok_line(id: u64, result: Value) -> String {
    json!({ "id": id, "result": result }).to_string()
}

/// A fake helper: answers each request with the lines `behavior` returns (none = stay silent).
pub(crate) struct FakeServer {
    pub path: PathBuf,
    pub seen: Arc<Mutex<Vec<Request>>>,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
    _dir: tempfile::TempDir,
}

impl FakeServer {
    pub(crate) fn start(
        behavior: impl Fn(&Request) -> Vec<String> + Send + Sync + 'static,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.sock");
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let behavior: Behavior = Arc::new(behavior);
        let seen: Arc<Mutex<Vec<Request>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let accept = {
            let (seen, stop) = (Arc::clone(&seen), Arc::clone(&stop));
            thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let (b, s, st) =
                                (Arc::clone(&behavior), Arc::clone(&seen), Arc::clone(&stop));
                            thread::spawn(move || serve_connection(stream, b, s, st));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            path,
            seen,
            stop,
            accept: Some(accept),
            _dir: dir,
        }
    }

    pub(crate) fn requests(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
    }
}

fn serve_connection(
    stream: UnixStream,
    behavior: Behavior,
    seen: Arc<Mutex<Vec<Request>>>,
    stop: Arc<AtomicBool>,
) {
    use std::io::BufRead;
    let _ = stream.set_nonblocking(false);
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut line = String::new();
    if std::io::BufReader::new(stream)
        .read_line(&mut line)
        .is_err()
    {
        return;
    }
    let Ok(request) = serde_json::from_str::<Request>(&line) else {
        return;
    };
    seen.lock().unwrap().push(request.clone());
    let replies = behavior(&request);
    for reply in &replies {
        let _ = writeln!(writer, "{reply}");
    }
    while replies.is_empty() && !stop.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(10));
    }
}

// ---- socket client ---------------------------------------------------------------------

fn echo_server() -> FakeServer {
    FakeServer::start(|r| {
        vec![ok_line(
            r.id,
            json!({ "method": r.method, "params": r.params }),
        )]
    })
}

#[test]
fn forwards_method_and_params_and_returns_the_result() {
    let server = echo_server();
    let client = SocketClient::new(server.path.clone());
    let params = json!({ "section": "hidden" });
    let reply = client
        .call("menubar.toggle", &params, Duration::from_secs(2))
        .unwrap()
        .unwrap();
    assert_eq!(reply["method"], "menubar.toggle");
    assert_eq!(reply["params"], params);
}

#[test]
fn null_params_are_sent_as_an_empty_object() {
    let server = echo_server();
    let client = SocketClient::new(server.path.clone());
    let reply = client
        .call("menubar.items", &Value::Null, Duration::from_secs(2))
        .unwrap()
        .unwrap();
    assert_eq!(reply["params"], json!({}));
}

#[test]
fn every_call_uses_a_fresh_id() {
    let server = echo_server();
    let client = SocketClient::new(server.path.clone());
    for _ in 0..3 {
        client
            .call("menubar.items", &Value::Null, Duration::from_secs(2))
            .unwrap()
            .unwrap();
    }
    let ids: Vec<u64> = server.requests().iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), 3);
    assert!(ids[0] < ids[1] && ids[1] < ids[2]);
}

#[test]
fn replies_for_other_ids_are_skipped() {
    let server = FakeServer::start(|r| {
        vec![
            ok_line(r.id + 100, json!("stray")),
            ok_line(r.id, json!("mine")),
        ]
    });
    let client = SocketClient::new(server.path.clone());
    let reply = client
        .call("menubar.status", &Value::Null, Duration::from_secs(2))
        .unwrap();
    assert_eq!(reply, Ok(json!("mine")));
}

#[test]
fn helper_errors_pass_through_verbatim() {
    let server = FakeServer::start(|r| {
        vec![json!({ "id": r.id, "error": "screen recording permission required" }).to_string()]
    });
    let client = SocketClient::new(server.path.clone());
    let reply = client
        .call(
            "menubar.item_image",
            &json!({"id": "1:2"}),
            Duration::from_secs(2),
        )
        .unwrap();
    assert_eq!(
        reply,
        Err("screen recording permission required".to_string())
    );
}

#[test]
fn a_missing_result_is_null() {
    let server = FakeServer::start(|r| vec![json!({ "id": r.id }).to_string()]);
    let client = SocketClient::new(server.path.clone());
    let reply = client
        .call("menubar.search.show", &Value::Null, Duration::from_secs(2))
        .unwrap();
    assert_eq!(reply, Ok(Value::Null));
}

#[test]
fn a_silent_helper_times_out() {
    let server = FakeServer::start(|_| Vec::new());
    let client = SocketClient::new(server.path.clone());
    let started = Instant::now();
    let reply = client.call("menubar.items", &Value::Null, Duration::from_millis(150));
    assert_eq!(reply, Err(CallError::Timeout));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn garbage_from_the_helper_is_an_error() {
    let server = FakeServer::start(|_| vec!["not json".to_string()]);
    let client = SocketClient::new(server.path.clone());
    let reply = client.call("menubar.items", &Value::Null, Duration::from_secs(2));
    assert!(matches!(reply, Err(CallError::Failed(m)) if m.contains("invalid reply")));
}

#[test]
fn a_dead_socket_is_unreachable() {
    let dir = tempfile::tempdir().unwrap();
    let client = SocketClient::new(dir.path().join("none.sock"));
    assert!(!client.is_alive());
    let reply = client.call("menubar.items", &Value::Null, Duration::from_secs(1));
    assert!(matches!(reply, Err(CallError::Unreachable(_))));
}

#[test]
fn slow_methods_get_the_long_timeout() {
    assert_eq!(call_timeout("menubar.move"), Duration::from_secs(20));
    assert_eq!(call_timeout("menubar.item_image"), Duration::from_secs(20));
    assert_eq!(call_timeout("menubar.items"), Duration::from_secs(8));
}

// ---- crash policy ----------------------------------------------------------------------

#[test]
fn backoff_doubles_and_gives_up_after_five_rapid_crashes() {
    let mut tracker = CrashTracker::default();
    let quick = Duration::from_secs(1);
    let secs = |n| CrashAction::RestartAfter(Duration::from_secs(n));
    assert_eq!(tracker.on_crash(quick), secs(1));
    assert_eq!(tracker.on_crash(quick), secs(2));
    assert_eq!(tracker.on_crash(quick), secs(4));
    assert_eq!(tracker.on_crash(quick), secs(8));
    assert_eq!(tracker.on_crash(quick), CrashAction::GiveUp);
}

#[test]
fn a_long_lived_helper_resets_the_crash_count() {
    let mut tracker = CrashTracker::default();
    for _ in 0..3 {
        tracker.on_crash(Duration::from_secs(1));
    }
    let healthy = Duration::from_secs(120);
    assert_eq!(
        tracker.on_crash(healthy),
        CrashAction::RestartAfter(Duration::from_secs(1))
    );
}

// ---- locations -------------------------------------------------------------------------

#[test]
fn socket_path_prefers_the_override_then_sits_next_to_the_daemon_socket() {
    let daemon = Endpoint::Path("/run/user/ow/openwindow/openwindow.sock".into());
    assert_eq!(
        resolve_socket_path(Some("/tmp/x.sock".into()), daemon.clone()),
        PathBuf::from("/tmp/x.sock")
    );
    assert_eq!(
        resolve_socket_path(Some(OsString::new()), daemon.clone()),
        PathBuf::from("/run/user/ow/openwindow/menubar.sock")
    );
    assert_eq!(
        resolve_socket_path(None, daemon),
        PathBuf::from("/run/user/ow/openwindow/menubar.sock")
    );
}

#[test]
fn helper_search_order_is_override_then_exe_dir_then_resources_then_path() {
    let path = std::env::join_paths(["/usr/local/bin", "/opt/bin"]).unwrap();
    let candidates = helper_candidates(
        Some(PathBuf::from("/custom/openwindow-menubar")),
        Some(Path::new("/App/Contents/MacOS")),
        Some(path.as_os_str()),
    );
    let expected: Vec<PathBuf> = [
        "/custom/openwindow-menubar",
        "/App/Contents/MacOS/openwindow-menubar",
        "/App/Contents/MacOS/../Resources/openwindow-menubar",
        "/usr/local/bin/openwindow-menubar",
        "/opt/bin/openwindow-menubar",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    assert_eq!(candidates, expected);

    // First existing candidate wins.
    let found = locate_helper(&candidates, |p| {
        p.starts_with("/App") || p.starts_with("/opt")
    });
    assert_eq!(found, Some(expected[1].clone()));
    let found = locate_helper(&candidates, |p| p.starts_with("/opt"));
    assert_eq!(found, Some(expected[4].clone()));
    assert_eq!(locate_helper(&candidates, |_| false), None);
}

#[test]
fn only_the_enabled_flag_of_menubar_json_is_read() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!settings_enabled(dir.path()), "absent file = disabled");
    let write = |text: &str| std::fs::write(dir.path().join("menubar.json"), text).unwrap();
    write(r#"{"enabled": true, "show_on_hover": false}"#);
    assert!(settings_enabled(dir.path()));
    write(r#"{"enabled": false}"#);
    assert!(!settings_enabled(dir.path()));
    write("not json");
    assert!(!settings_enabled(dir.path()));
    write(r#"{"show_on_hover": true}"#);
    assert!(!settings_enabled(dir.path()));
}

// ---- supervisor with a fake launcher ---------------------------------------------------

#[derive(Default)]
struct World {
    alive: AtomicBool,
    spawns: AtomicUsize,
    children: Mutex<Vec<Arc<ChildState>>>,
    pid_signals: Mutex<Vec<(u32, Signal)>>,
    stale_alive: AtomicBool,
}

#[derive(Default)]
struct ChildState {
    exit: Mutex<Option<Exit>>,
    signals: Mutex<Vec<Signal>>,
}

struct FakeClient(Arc<World>);

impl HelperClient for FakeClient {
    fn is_alive(&self) -> bool {
        self.0.alive.load(Ordering::SeqCst)
    }
    fn call(&self, method: &str, _: &Value, _: Duration) -> Result<Reply, CallError> {
        if self.is_alive() {
            Ok(Ok(json!({ "answered": method })))
        } else {
            Err(CallError::Unreachable("fake: down".into()))
        }
    }
}

#[derive(Clone, Copy)]
struct Behavior2 {
    obey_term: bool,
    becomes_alive: bool,
    dies_at_once: bool,
}

const WELL_BEHAVED: Behavior2 = Behavior2 {
    obey_term: true,
    becomes_alive: true,
    dies_at_once: false,
};

struct FakeLauncher {
    world: Arc<World>,
    how: Behavior2,
}

struct FakeChild {
    world: Arc<World>,
    state: Arc<ChildState>,
    pid: u32,
    obey_term: bool,
}

impl Child for FakeChild {
    fn pid(&self) -> u32 {
        self.pid
    }
    fn try_wait(&mut self) -> io::Result<Option<Exit>> {
        Ok(self.state.exit.lock().unwrap().clone())
    }
    fn signal(&mut self, signal: Signal) {
        self.state.signals.lock().unwrap().push(signal);
        if signal == Signal::Kill || self.obey_term {
            self.world.alive.store(false, Ordering::SeqCst);
            *self.state.exit.lock().unwrap() = Some(Exit {
                success: false,
                description: "signal".into(),
            });
        }
    }
}

impl Launcher for FakeLauncher {
    fn spawn(&self, _: &Path) -> io::Result<Box<dyn Child>> {
        let n = self.world.spawns.fetch_add(1, Ordering::SeqCst);
        self.world
            .alive
            .store(self.how.becomes_alive, Ordering::SeqCst);
        let state = Arc::new(ChildState::default());
        if self.how.dies_at_once {
            *state.exit.lock().unwrap() = Some(Exit {
                success: false,
                description: "exit status: 1".into(),
            });
        }
        self.world.children.lock().unwrap().push(Arc::clone(&state));
        Ok(Box::new(FakeChild {
            world: Arc::clone(&self.world),
            state,
            pid: 1000 + n as u32,
            obey_term: self.how.obey_term,
        }))
    }
    fn is_helper_pid(&self, pid: u32) -> bool {
        pid == 4242 && self.world.stale_alive.load(Ordering::SeqCst)
    }
    fn signal_pid(&self, pid: u32, signal: Signal) {
        self.world.pid_signals.lock().unwrap().push((pid, signal));
        if signal == Signal::Kill || self.how.obey_term {
            self.world.stale_alive.store(false, Ordering::SeqCst);
        }
    }
}

struct Rig {
    sup: Arc<Supervisor>,
    world: Arc<World>,
    pid_file: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig(how: Behavior2, binary: Option<&str>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("menubar.pid");
    let world = Arc::new(World::default());
    let binary = binary.map(PathBuf::from);
    let sup = Supervisor::new(
        Arc::new(FakeClient(Arc::clone(&world))),
        Arc::new(FakeLauncher {
            world: Arc::clone(&world),
            how,
        }),
        Box::new(move || binary.clone()),
        pid_file.clone(),
        Timing {
            ready_timeout: Duration::from_millis(200),
            poll: Duration::from_millis(2),
            stop_grace: Duration::from_millis(100),
            // The watchdog thread is exercised by calling watch_tick directly.
            watch_interval: Duration::from_secs(600),
        },
    );
    Rig {
        sup,
        world,
        pid_file,
        _dir: dir,
    }
}

fn spawns(rig: &Rig) -> usize {
    rig.world.spawns.load(Ordering::SeqCst)
}

fn crash_latest(rig: &Rig) {
    let child = rig.world.children.lock().unwrap().last().cloned().unwrap();
    *child.exit.lock().unwrap() = Some(Exit {
        success: false,
        description: "signal: 11".into(),
    });
    rig.world.alive.store(false, Ordering::SeqCst);
}

fn force_restart_due(rig: &Rig) {
    rig.sup.lock().restart_at = Some(Instant::now());
}

#[test]
fn the_first_call_starts_the_helper_once_and_records_its_pid() {
    let rig = rig(WELL_BEHAVED, Some("/bin/openwindow-menubar"));
    rig.sup.ensure_running().unwrap();
    rig.sup.ensure_running().unwrap();
    assert_eq!(spawns(&rig), 1);
    assert_eq!(std::fs::read_to_string(&rig.pid_file).unwrap(), "1000");
    rig.sup.shutdown();
}

#[test]
fn forward_starts_a_dead_helper_then_retries_the_call() {
    let rig = rig(WELL_BEHAVED, Some("/bin/openwindow-menubar"));
    let reply = rig.sup.forward("menubar.items", &Value::Null).unwrap();
    assert_eq!(reply, json!({ "answered": "menubar.items" }));
    assert_eq!(spawns(&rig), 1);
    rig.sup.shutdown();
}

#[test]
fn a_missing_binary_gives_a_clear_error_and_status_reports_not_running() {
    let rig = rig(WELL_BEHAVED, None);
    let error = rig.sup.forward("menubar.items", &Value::Null).unwrap_err();
    assert!(error.contains("openwindow-menubar not found"), "{error}");
    let status = rig.sup.status().unwrap();
    assert_eq!(status["supported"], json!(true));
    assert_eq!(status["running"], json!(false));
    assert_eq!(status["helper_found"], json!(false));
    assert_eq!(spawns(&rig), 0, "status never starts the helper");
}

#[test]
fn status_with_the_helper_down_does_not_start_it() {
    let rig = rig(WELL_BEHAVED, Some("/bin/openwindow-menubar"));
    let status = rig.sup.status().unwrap();
    assert_eq!(status["running"], json!(false));
    assert_eq!(status["helper_found"], json!(true));
    assert_eq!(spawns(&rig), 0);
}

#[test]
fn status_fills_in_supported_and_running_when_the_helper_omits_them() {
    let server = FakeServer::start(|r| vec![ok_line(r.id, json!({ "version": "1" }))]);
    let world = Arc::new(World::default());
    let sup = Supervisor::new(
        Arc::new(SocketClient::new(server.path.clone())),
        Arc::new(FakeLauncher {
            world,
            how: WELL_BEHAVED,
        }),
        Box::new(|| None),
        PathBuf::from("/nonexistent/menubar.pid"),
        Timing::default(),
    );
    let status = sup.status().unwrap();
    assert_eq!(status["version"], "1");
    assert_eq!(status["supported"], json!(true));
    assert_eq!(status["running"], json!(true));
}

#[test]
fn a_crashed_helper_restarts_with_backoff_and_five_rapid_crashes_give_up() {
    let rig = rig(WELL_BEHAVED, Some("/bin/openwindow-menubar"));
    rig.sup.ensure_running().unwrap();
    for crashes in 1..=4 {
        crash_latest(&rig);
        rig.sup.watch_tick();
        assert!(rig.sup.lock().restart_at.is_some());
        let early = rig.sup.ensure_running().unwrap_err();
        assert!(early.contains("restarting in"), "{early}");
        assert_eq!(spawns(&rig), crashes, "no respawn before the backoff ends");
        force_restart_due(&rig);
        rig.sup.watch_tick();
        assert_eq!(spawns(&rig), crashes + 1);
    }
    crash_latest(&rig);
    rig.sup.watch_tick();
    let error = rig.sup.ensure_running().unwrap_err();
    assert!(error.contains("crashed 5 times"), "{error}");
    force_restart_due(&rig);
    rig.sup.watch_tick();
    assert_eq!(spawns(&rig), 5, "gave up: no further spawn");
    let status = rig.sup.status().unwrap();
    assert!(status["error"]
        .as_str()
        .unwrap()
        .contains("crashed 5 times"));
}

#[test]
fn a_clean_exit_is_not_a_crash_and_the_next_call_starts_the_helper_again() {
    let rig = rig(WELL_BEHAVED, Some("/bin/openwindow-menubar"));
    rig.sup.ensure_running().unwrap();
    let child = rig.world.children.lock().unwrap()[0].clone();
    *child.exit.lock().unwrap() = Some(Exit {
        success: true,
        description: "exit status: 0".into(),
    });
    rig.world.alive.store(false, Ordering::SeqCst);
    rig.sup.watch_tick();
    assert!(rig.sup.lock().restart_at.is_none());
    rig.sup.ensure_running().unwrap();
    assert_eq!(spawns(&rig), 2);
    rig.sup.shutdown();
}

#[test]
fn a_helper_that_dies_during_startup_is_reported() {
    let how = Behavior2 {
        becomes_alive: false,
        dies_at_once: true,
        ..WELL_BEHAVED
    };
    let rig = rig(how, Some("/bin/openwindow-menubar"));
    let error = rig.sup.ensure_running().unwrap_err();
    assert!(error.contains("exited during startup"), "{error}");
    assert!(error.contains("exit status: 1"), "{error}");
}

#[test]
fn a_helper_that_never_opens_its_socket_is_stopped_and_reported() {
    let how = Behavior2 {
        becomes_alive: false,
        ..WELL_BEHAVED
    };
    let rig = rig(how, Some("/bin/openwindow-menubar"));
    let error = rig.sup.ensure_running().unwrap_err();
    assert!(error.contains("did not open its socket"), "{error}");
    let child = rig.world.children.lock().unwrap()[0].clone();
    assert_eq!(*child.signals.lock().unwrap(), vec![Signal::Term]);
}

#[test]
fn shutdown_terminates_the_child_it_started_and_removes_the_pid_file() {
    let rig = rig(WELL_BEHAVED, Some("/bin/openwindow-menubar"));
    rig.sup.ensure_running().unwrap();
    rig.sup.shutdown();
    let child = rig.world.children.lock().unwrap()[0].clone();
    assert_eq!(*child.signals.lock().unwrap(), vec![Signal::Term]);
    assert!(!rig.pid_file.exists());
    assert!(rig
        .sup
        .ensure_running()
        .unwrap_err()
        .contains("shutting down"));
}

#[test]
fn shutdown_escalates_to_sigkill_when_the_helper_ignores_sigterm() {
    let how = Behavior2 {
        obey_term: false,
        ..WELL_BEHAVED
    };
    let rig = rig(how, Some("/bin/openwindow-menubar"));
    rig.sup.ensure_running().unwrap();
    rig.sup.shutdown();
    let child = rig.world.children.lock().unwrap()[0].clone();
    assert_eq!(
        *child.signals.lock().unwrap(),
        vec![Signal::Term, Signal::Kill]
    );
}

#[test]
fn shutdown_never_touches_a_helper_it_did_not_start() {
    let rig = rig(WELL_BEHAVED, Some("/bin/openwindow-menubar"));
    // Somebody else's helper already answers on the socket.
    rig.world.alive.store(true, Ordering::SeqCst);
    rig.sup.ensure_running().unwrap();
    rig.sup.forward("menubar.items", &Value::Null).unwrap();
    rig.sup.shutdown();
    assert_eq!(spawns(&rig), 0);
    assert!(
        rig.world.alive.load(Ordering::SeqCst),
        "helper left running"
    );
    assert!(rig.world.pid_signals.lock().unwrap().is_empty());
}

#[test]
fn a_helper_left_by_a_crashed_daemon_is_stopped_before_a_new_one_starts() {
    let rig = rig(WELL_BEHAVED, Some("/bin/openwindow-menubar"));
    std::fs::write(&rig.pid_file, "4242").unwrap();
    rig.world.stale_alive.store(true, Ordering::SeqCst);
    rig.sup.ensure_running().unwrap();
    assert_eq!(
        *rig.world.pid_signals.lock().unwrap(),
        vec![(4242, Signal::Term)]
    );
    assert_eq!(spawns(&rig), 1);
    assert_eq!(std::fs::read_to_string(&rig.pid_file).unwrap(), "1000");
    rig.sup.shutdown();
}

#[test]
fn a_stale_helper_that_ignores_sigterm_gets_sigkill() {
    let how = Behavior2 {
        obey_term: false,
        ..WELL_BEHAVED
    };
    let rig = rig(how, Some("/bin/openwindow-menubar"));
    std::fs::write(&rig.pid_file, "4242").unwrap();
    rig.world.stale_alive.store(true, Ordering::SeqCst);
    rig.sup.ensure_running().unwrap();
    assert_eq!(
        *rig.world.pid_signals.lock().unwrap(),
        vec![(4242, Signal::Term), (4242, Signal::Kill)]
    );
    rig.sup.shutdown();
}

#[test]
fn a_pid_file_naming_an_unrelated_process_is_ignored() {
    let rig = rig(WELL_BEHAVED, Some("/bin/openwindow-menubar"));
    std::fs::write(&rig.pid_file, "777").unwrap();
    rig.sup.ensure_running().unwrap();
    assert!(rig.world.pid_signals.lock().unwrap().is_empty());
    rig.sup.shutdown();
}
