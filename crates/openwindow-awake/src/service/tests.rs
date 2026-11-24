use super::*;
use crate::platform::{ClosedDisplay, Idle, Inhibitor};
use chrono::Timelike;
use std::sync::atomic::AtomicU64;

type Shared<T> = Arc<Mutex<T>>;

struct FakeInhibitor {
    calls: Shared<Vec<(bool, bool)>>,
    fail: Arc<AtomicBool>,
    availability: Result<(), String>,
}

impl Inhibitor for FakeInhibitor {
    fn availability(&self) -> Result<(), String> {
        self.availability.clone()
    }

    fn apply(&mut self, system: bool, display: bool) -> Result<(), String> {
        if self.fail.load(Ordering::SeqCst) {
            return Err("assertion refused".into());
        }
        lock(&self.calls).push((system, display));
        Ok(())
    }
}

struct FakeClosed {
    calls: Shared<Vec<bool>>,
    error: Option<String>,
}

impl ClosedDisplay for FakeClosed {
    fn apply(&mut self, enabled: bool) -> Result<(), String> {
        lock(&self.calls).push(enabled);
        match &self.error {
            Some(e) if enabled => Err(e.clone()),
            _ => Ok(()),
        }
    }
}

struct FakeIdle {
    idle: Arc<AtomicU64>,
    launches: Arc<AtomicU64>,
}

impl Idle for FakeIdle {
    fn idle_secs(&mut self) -> Result<u64, String> {
        Ok(self.idle.load(Ordering::SeqCst))
    }

    fn start_screensaver(&mut self) -> Result<(), String> {
        self.launches.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct FakeProbe {
    env: Shared<Environment>,
    needs: Shared<Vec<Needs>>,
}

impl Probe for FakeProbe {
    fn read(&mut self, needs: Needs, _dirs: &[PathBuf]) -> Environment {
        lock(&self.needs).push(needs);
        lock(&self.env).clone()
    }
}

struct Rig {
    service: AwakeService,
    inhibits: Shared<Vec<(bool, bool)>>,
    inhibit_fails: Arc<AtomicBool>,
    closed: Shared<Vec<bool>>,
    idle: Arc<AtomicU64>,
    launches: Arc<AtomicU64>,
    env: Shared<Environment>,
    probed: Shared<Vec<Needs>>,
    now: Arc<AtomicU64>,
    dir: tempfile::TempDir,
}

#[derive(Default)]
struct Options {
    availability_error: Option<String>,
    closed_error: Option<String>,
}

fn rig_in(dir: tempfile::TempDir, options: Options) -> Rig {
    let inhibits = Shared::default();
    let inhibit_fails = Arc::new(AtomicBool::new(false));
    let closed = Shared::default();
    let idle = Arc::new(AtomicU64::new(0));
    let launches = Arc::new(AtomicU64::new(0));
    let env = Shared::default();
    let probed = Shared::default();
    let now = Arc::new(AtomicU64::new(1_000_000));
    let backends = Backends {
        inhibitor: Box::new(FakeInhibitor {
            calls: Arc::clone(&inhibits),
            fail: Arc::clone(&inhibit_fails),
            availability: options.availability_error.map_or(Ok(()), Err),
        }),
        closed_display: Box::new(FakeClosed {
            calls: Arc::clone(&closed),
            error: options.closed_error,
        }),
        idle: Box::new(FakeIdle {
            idle: Arc::clone(&idle),
            launches: Arc::clone(&launches),
        }),
    };
    let clock_now = Arc::clone(&now);
    let service = AwakeService::with_parts(
        dir.path().to_path_buf(),
        PathBuf::from("/dl"),
        backends,
        Box::new(FakeProbe {
            env: Arc::clone(&env),
            needs: Arc::clone(&probed),
        }),
        Box::new(move || clock_now.load(Ordering::SeqCst)),
        false,
    );
    Rig {
        service,
        inhibits,
        inhibit_fails,
        closed,
        idle,
        launches,
        env,
        probed,
        now,
        dir,
    }
}

fn rig() -> Rig {
    rig_in(tempfile::tempdir().unwrap(), Options::default())
}

impl Rig {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.service.handle(method, &params).unwrap()
    }

    fn advance(&self, ms: u64) {
        self.now.fetch_add(ms, Ordering::SeqCst);
        self.service.tick();
    }

    fn last_inhibit(&self) -> Option<(bool, bool)> {
        lock(&self.inhibits).last().copied()
    }

    fn set_env(&self, apply: impl FnOnce(&mut Environment)) {
        apply(&mut lock(&self.env));
    }
}

#[test]
fn indefinite_session_holds_the_machine_awake_until_ended() {
    let rig = rig();
    let status = rig
        .call("awake.start", json!({"mode": "indefinite"}))
        .unwrap();
    assert_eq!(status["active"], json!(true));
    rig.service.tick();
    assert_eq!(rig.last_inhibit(), Some((true, true)));
    assert_eq!(
        rig.call("awake.status", Value::Null).unwrap()["display_awake"],
        json!(true)
    );

    let status = rig.call("awake.end", Value::Null).unwrap();
    assert_eq!(status["active"], json!(false));
    assert_eq!(status["last_end"]["reason"], json!("user"));
    rig.service.tick();
    assert_eq!(rig.last_inhibit(), Some((false, false)));
}

#[test]
fn duration_session_reports_remaining_time_and_expires() {
    let rig = rig();
    rig.call("awake.start", json!({"mode": "duration", "seconds": 90}))
        .unwrap();
    rig.advance(30_000);
    let status = rig.call("awake.status", Value::Null).unwrap();
    assert_eq!(status["manual"]["remaining_secs"], json!(60));
    assert_eq!(status["manual"]["ends_ms"], json!(1_090_000));
    rig.advance(60_000);
    let status = rig.call("awake.status", Value::Null).unwrap();
    assert_eq!(status["active"], json!(false));
    assert_eq!(status["last_end"]["reason"], json!("expired"));
    assert_eq!(rig.last_inhibit(), Some((false, false)));
}

#[test]
fn allowing_display_sleep_holds_only_the_system() {
    let rig = rig();
    rig.call("awake.settings.set", json!({"allow_display_sleep": true}))
        .unwrap();
    rig.call("awake.start", json!({})).unwrap();
    rig.service.tick();
    assert_eq!(rig.last_inhibit(), Some((true, false)));
    rig.call(
        "awake.start",
        json!({"mode": "indefinite", "allow_display_sleep": false}),
    )
    .unwrap();
    rig.service.tick();
    assert_eq!(rig.last_inhibit(), Some((true, true)));
}

#[test]
fn toggle_starts_the_default_session_then_ends_it() {
    let rig = rig();
    rig.call(
        "awake.settings.set",
        json!({"default_session": {"mode": "duration", "seconds": 600}}),
    )
    .unwrap();
    let on = rig.call("awake.toggle", Value::Null).unwrap();
    assert_eq!(on["manual"]["spec"]["seconds"], json!(600));
    let off = rig.call("awake.toggle", Value::Null).unwrap();
    assert_eq!(off["active"], json!(false));
}

#[test]
fn while_app_needs_a_running_app_and_ends_when_it_quits() {
    let rig = rig();
    let err = rig.call("awake.start", json!({"mode": "while_app", "app": "Xcode"}));
    assert_eq!(err.unwrap_err(), "app not running: Xcode");

    rig.set_env(|e| e.apps = vec!["Xcode".into()]);
    rig.call("awake.start", json!({"mode": "while_app", "app": "xcode"}))
        .unwrap();
    rig.service.tick();
    assert!(lock(&rig.probed).iter().any(|n| n.apps));
    assert_eq!(rig.last_inhibit(), Some((true, true)));

    rig.set_env(|e| e.apps.clear());
    rig.advance(1000);
    let status = rig.call("awake.status", Value::Null).unwrap();
    assert_eq!(status["last_end"]["reason"], json!("app_exited"));
    assert_eq!(rig.last_inhibit(), Some((false, false)));
}

#[test]
fn an_unsupported_app_listing_refuses_while_app() {
    let rig = rig();
    rig.set_env(|e| {
        e.unsupported
            .insert("apps".into(), "no process access".into());
    });
    let err = rig
        .call("awake.start", json!({"mode": "while_app", "app": "x"}))
        .unwrap_err();
    assert!(err.contains("no process access"));
}

#[test]
fn triggers_keep_the_machine_awake_without_a_session() {
    let rig = rig();
    let added = rig
        .call(
            "awake.triggers.add",
            json!({"name": "Build", "conditions": [{"type": "app_running", "app": "Xcode"}]}),
        )
        .unwrap();
    let id = added["id"].as_u64().unwrap();
    rig.service.tick();
    assert_eq!(rig.last_inhibit(), None, "no match yet, nothing to apply");

    rig.set_env(|e| e.apps = vec!["Xcode".into()]);
    rig.service.tick();
    assert_eq!(rig.last_inhibit(), Some((true, true)));
    let status = rig.call("awake.status", Value::Null).unwrap();
    assert_eq!(status["triggers_active"], json!([id]));
    assert_eq!(status["manual"], Value::Null);
    let list = rig.call("awake.triggers.list", Value::Null).unwrap();
    assert_eq!(list[0]["active"], json!(true));

    rig.call("awake.triggers.update", json!({"id": id, "enabled": false}))
        .unwrap();
    rig.service.tick();
    assert_eq!(rig.last_inhibit(), Some((false, false)));

    rig.call("awake.triggers.update", json!({"id": id, "enabled": true}))
        .unwrap();
    rig.service.tick();
    rig.call("awake.triggers.remove", json!({"id": id}))
        .unwrap();
    rig.service.tick();
    assert_eq!(rig.last_inhibit(), Some((false, false)));
    assert!(rig
        .call("awake.triggers.remove", json!({"id": id}))
        .unwrap_err()
        .contains("unknown trigger"));
}

#[test]
fn trigger_errors_surface_as_a_field() {
    let rig = rig();
    rig.call(
        "awake.triggers.add",
        json!({"name": "Home", "conditions": [{"type": "wifi", "ssid": "Home"}]}),
    )
    .unwrap();
    rig.set_env(|e| {
        e.unsupported.insert("wifi".into(), "hidden".into());
    });
    rig.service.tick();
    let list = rig.call("awake.triggers.list", Value::Null).unwrap();
    assert_eq!(list[0]["active"], json!(false));
    assert_eq!(list[0]["error"], json!("wifi: hidden"));
}

#[test]
fn triggers_and_settings_survive_a_restart() {
    let rig = rig();
    rig.call("awake.settings.set", json!({"clock_24h": false}))
        .unwrap();
    rig.call(
        "awake.triggers.add",
        json!({"name": "VPN", "conditions": [{"type": "vpn"}], "match": "any"}),
    )
    .unwrap();
    let next = rig
        .call(
            "awake.triggers.add",
            json!({"name": "AC", "conditions": [{"type": "ac_power"}]}),
        )
        .unwrap();
    assert_eq!(next["id"], json!(2));
    let Rig { dir, .. } = rig;
    let again = rig_in(dir, Options::default());
    assert_eq!(
        again.call("awake.settings.get", Value::Null).unwrap()["clock_24h"],
        json!(false)
    );
    let list = again.call("awake.triggers.list", Value::Null).unwrap();
    assert_eq!(list.as_array().map(Vec::len), Some(2));
    let third = again
        .call(
            "awake.triggers.add",
            json!({"name": "x", "conditions": [{"type": "vpn"}]}),
        )
        .unwrap();
    assert_eq!(third["id"], json!(3));
}

#[test]
fn invalid_requests_change_nothing() {
    let rig = rig();
    for (method, params) in [
        ("awake.start", json!({"mode": "duration"})),
        ("awake.start", json!({"mode": "until", "until_ms": 5})),
        ("awake.settings.set", json!({"bogus": true})),
        ("awake.settings.set", json!({"end_on_low_battery_pct": 100})),
        ("awake.triggers.add", json!({"name": "x"})),
        (
            "awake.triggers.add",
            json!({"name": "x", "conditions": [{"type": "nope"}]}),
        ),
        ("awake.triggers.update", json!({"id": 99, "name": "y"})),
    ] {
        assert!(
            rig.call(method, params.clone()).is_err(),
            "{method} {params}"
        );
    }
    assert_eq!(
        rig.call("awake.status", Value::Null).unwrap()["active"],
        json!(false)
    );
    assert_eq!(
        rig.call("awake.settings.get", Value::Null).unwrap(),
        serde_json::to_value(Settings::default()).unwrap()
    );
}

#[test]
fn an_unavailable_backend_refuses_to_start() {
    let rig = rig_in(
        tempfile::tempdir().unwrap(),
        Options {
            availability_error: Some("no logind".into()),
            ..Options::default()
        },
    );
    assert_eq!(rig.call("awake.start", json!({})).unwrap_err(), "no logind");
    let status = rig.call("awake.status", Value::Null).unwrap();
    assert_eq!(
        (status["supported"].clone(), status["backend_error"].clone()),
        (json!(false), json!("no logind"))
    );
}

#[test]
fn a_failing_inhibitor_is_reported_and_retried_later() {
    let rig = rig();
    rig.inhibit_fails.store(true, Ordering::SeqCst);
    rig.call("awake.start", json!({})).unwrap();
    rig.service.tick();
    let status = rig.call("awake.status", Value::Null).unwrap();
    assert_eq!(status["backend_error"], json!("assertion refused"));
    assert_eq!(status["display_awake"], json!(false));

    rig.inhibit_fails.store(false, Ordering::SeqCst);
    rig.advance(1_000);
    assert_eq!(rig.last_inhibit(), None, "still backing off");
    rig.advance(INHIBIT_RETRY_MS);
    assert_eq!(rig.last_inhibit(), Some((true, true)));
    assert_eq!(
        rig.call("awake.status", Value::Null).unwrap()["backend_error"],
        Value::Null
    );
}

#[test]
fn closed_display_is_applied_once_per_change_and_errors_are_kept() {
    let rig = rig();
    rig.call("awake.settings.set", json!({"closed_display": true}))
        .unwrap();
    rig.service.tick();
    assert!(
        lock(&rig.closed).is_empty(),
        "not asked while nothing keeps the machine awake"
    );
    rig.call("awake.start", json!({})).unwrap();
    rig.service.tick();
    rig.advance(1_000);
    assert_eq!(*lock(&rig.closed), vec![true]);
    assert_eq!(
        rig.call("awake.status", Value::Null).unwrap()["closed_display"]["active"],
        json!(true)
    );
    rig.call("awake.end", Value::Null).unwrap();
    rig.service.tick();
    assert_eq!(*lock(&rig.closed), vec![true, false]);

    let refused = rig_in(
        tempfile::tempdir().unwrap(),
        Options {
            closed_error: Some("needs root".into()),
            ..Options::default()
        },
    );
    refused
        .call("awake.settings.set", json!({"closed_display": true}))
        .unwrap();
    refused.call("awake.start", json!({})).unwrap();
    refused.service.tick();
    refused.advance(1_000);
    let closed = refused.call("awake.status", Value::Null).unwrap()["closed_display"].clone();
    assert_eq!(
        (closed["active"].clone(), closed["error"].clone()),
        (json!(false), json!("needs root"))
    );
    assert_eq!(
        *lock(&refused.closed),
        vec![true],
        "a refusal is not retried every tick"
    );
}

#[test]
fn the_screensaver_starts_once_after_the_idle_time_and_rearms_on_activity() {
    let rig = rig();
    rig.call("awake.settings.set", json!({"screensaver_after_mins": 2}))
        .unwrap();
    rig.call("awake.start", json!({})).unwrap();
    rig.idle.store(119, Ordering::SeqCst);
    rig.advance(IDLE_POLL_MS);
    assert_eq!(rig.launches.load(Ordering::SeqCst), 0);
    rig.idle.store(120, Ordering::SeqCst);
    rig.advance(IDLE_POLL_MS);
    rig.idle.store(200, Ordering::SeqCst);
    rig.advance(IDLE_POLL_MS);
    assert_eq!(rig.launches.load(Ordering::SeqCst), 1);
    rig.idle.store(1, Ordering::SeqCst);
    rig.advance(IDLE_POLL_MS);
    rig.idle.store(130, Ordering::SeqCst);
    rig.advance(IDLE_POLL_MS);
    assert_eq!(rig.launches.load(Ordering::SeqCst), 2);
    let status = rig.call("awake.status", Value::Null).unwrap();
    assert_eq!(status["screensaver"]["launched"], json!(true));
}

#[test]
fn start_on_launch_starts_the_default_session() {
    let dir = tempfile::tempdir().unwrap();
    {
        let first = rig_in(tempfile::tempdir().unwrap(), Options::default());
        first
            .call("awake.settings.set", json!({"start_on_launch": true}))
            .unwrap();
        std::fs::copy(
            first.dir.path().join("awake.json"),
            dir.path().join("awake.json"),
        )
        .unwrap();
    }
    let rig = rig_in(dir, Options::default());
    assert_eq!(
        rig.call("awake.status", Value::Null).unwrap()["active"],
        json!(true)
    );
}

#[test]
fn shutdown_releases_everything() {
    let rig = rig();
    rig.call("awake.settings.set", json!({"closed_display": true}))
        .unwrap();
    rig.call("awake.start", json!({})).unwrap();
    rig.service.tick();
    rig.service.shutdown();
    assert_eq!(rig.last_inhibit(), Some((false, false)));
    assert_eq!(lock(&rig.closed).last(), Some(&false));
}

#[test]
fn environment_lists_everything_for_the_pickers() {
    let rig = rig();
    rig.set_env(|e| e.wifi = Some("Home".into()));
    let env = rig.call("awake.environment", Value::Null).unwrap();
    assert_eq!(env["wifi"], json!("Home"));
    assert_eq!(env["download_dir"], json!("/dl"));
    assert!(lock(&rig.probed).last().is_some_and(|n| *n == Needs::all()));
}

#[test]
fn other_namespaces_fall_through() {
    let rig = rig();
    assert!(rig.service.handle("ports.list", &Value::Null).is_none());
    assert!(rig.service.handle("awake.nope", &Value::Null).is_none());
}

#[test]
fn until_resolution_picks_the_next_matching_wall_clock_time() {
    let now = Local
        .with_ymd_and_hms(2026, 3, 10, 16, 0, 0)
        .single()
        .unwrap();
    let local = |ms: u64| {
        Local
            .timestamp_millis_opt(i64::try_from(ms).unwrap())
            .single()
            .unwrap()
    };
    let later = local(next_local_occurrence(now, 17, 30).unwrap());
    assert_eq!((later.hour(), later.minute()), (17, 30));
    assert_eq!(later.date_naive(), now.date_naive());
    let tomorrow = local(next_local_occurrence(now, 15, 0).unwrap());
    assert_eq!((tomorrow.hour(), tomorrow.minute()), (15, 0));
    assert_eq!(
        tomorrow.date_naive(),
        now.date_naive() + ChronoDuration::days(1)
    );
    assert!(
        next_local_occurrence(now, 16, 0).unwrap() > u64::try_from(now.timestamp_millis()).unwrap()
    );
}

#[test]
fn resolve_rejects_past_and_far_future_end_times() {
    let spec = |ms| SessionSpec::from_value(&json!({"mode": "until", "until_ms": ms})).unwrap();
    assert!(resolve(spec(5), 10).unwrap_err().contains("past"));
    let far = 10 + MAX_SESSION_SECS * 1000 + 1;
    assert!(resolve(spec(far), 10).unwrap_err().contains("at most"));
    let ok = resolve(spec(60_000), 10).unwrap();
    assert_eq!(
        ok.mode,
        Mode::Until {
            until_ms: Some(60_000),
            local_time: None
        }
    );
    let via_local =
        SessionSpec::from_value(&json!({"mode": "until", "local_time": "09:15"})).unwrap();
    let resolved = resolve(via_local, 1_700_000_000_000).unwrap();
    assert!(
        matches!(resolved.mode, Mode::Until { until_ms: Some(ms), local_time: None } if ms > 1_700_000_000_000)
    );
}
