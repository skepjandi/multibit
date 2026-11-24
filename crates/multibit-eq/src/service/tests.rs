use super::*;
use serde_json::json;
use std::sync::atomic::AtomicUsize;

struct Shared {
    swaps: AtomicUsize,
    last: Mutex<Option<Pipeline>>,
    starts: AtomicUsize,
}

struct FakeBackend {
    shared: Arc<Shared>,
    fail: Option<String>,
}

struct FakeSession {
    format: Format,
    stats: Arc<Stats>,
    shared: Arc<Shared>,
}

impl Backend for FakeBackend {
    fn devices(&self) -> DeviceList {
        DeviceList {
            host: "Fake".into(),
            inputs: vec![],
            outputs: vec![],
        }
    }

    fn start(
        &self,
        _: &Selection,
        build: &mut dyn FnMut(&Format) -> Pipeline,
    ) -> Result<Box<dyn Session>, String> {
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        let format = Format {
            host: "Fake".into(),
            input_id: "in-1".into(),
            input_name: "Loopback".into(),
            output_id: "out-1".into(),
            output_name: "Fake Speakers".into(),
            sample_rate: 48_000,
            in_channels: 2,
            out_channels: 2,
        };
        let pipeline = build(&format);
        self.shared.starts.fetch_add(1, Ordering::Relaxed);
        *self.shared.last.lock().unwrap() = Some(pipeline);
        Ok(Box::new(FakeSession {
            format,
            stats: Arc::new(Stats::default()),
            shared: Arc::clone(&self.shared),
        }))
    }
}

impl Session for FakeSession {
    fn format(&self) -> &Format {
        &self.format
    }
    fn stats(&self) -> Arc<Stats> {
        Arc::clone(&self.stats)
    }
    fn swap(&self, pipeline: Pipeline) {
        self.shared.swaps.fetch_add(1, Ordering::Relaxed);
        *self.shared.last.lock().unwrap() = Some(pipeline);
    }
}

fn service(dir: &Path) -> (EqService, Arc<Shared>) {
    service_with(dir, None)
}

fn service_with(dir: &Path, fail: Option<&str>) -> (EqService, Arc<Shared>) {
    let shared = Arc::new(Shared {
        swaps: AtomicUsize::new(0),
        last: Mutex::new(None),
        starts: AtomicUsize::new(0),
    });
    let backend = FakeBackend {
        shared: Arc::clone(&shared),
        fail: fail.map(str::to_string),
    };
    (
        EqService::with_backend(dir.to_path_buf(), Box::new(backend)),
        shared,
    )
}

fn call(s: &EqService, method: &str, params: Value) -> Result<Value, String> {
    s.handle(&format!("eq.{method}"), &params).unwrap()
}

fn run_through_last(shared: &Shared, input: f32) -> f32 {
    let mut guard = shared.last.lock().unwrap();
    let pipeline = guard.as_mut().unwrap();
    let mut buffer = vec![input; 2];
    pipeline.process(&mut buffer);
    buffer[0]
}

#[test]
fn ignores_other_namespaces_and_seeds_the_default_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = service(dir.path());
    assert!(s.handle("mouse.status", &json!({})).is_none());
    let files = call(&s, "config_files", json!({})).unwrap();
    let names: Vec<&str> = files["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["file"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["config.txt", "example.txt"]);
    let status = call(&s, "status", json!({})).unwrap();
    assert_eq!(status["enabled"], false);
    assert_eq!(status["running"], false);
    s.shutdown();
}

#[test]
fn enabling_runs_the_configuration_and_saving_reloads_it() {
    let dir = tempfile::tempdir().unwrap();
    let (s, shared) = service(dir.path());
    call(
        &s,
        "config_write",
        json!({ "text": "Preamp: -6.0206 dB\n" }),
    )
    .unwrap();
    let status = call(&s, "enable", json!({ "enabled": true })).unwrap();
    assert_eq!(status["running"], true);
    assert_eq!(
        status["steps"], 1,
        "commands default to the post-mix stage, so the pre-mix pass adds nothing"
    );
    assert!((run_through_last(&shared, 0.8) - 0.4).abs() < 1e-3);

    let before = shared.swaps.load(Ordering::Relaxed);
    let reply = call(
        &s,
        "config_write",
        json!({ "text": "Preamp: -12.0412 dB\nPreamp: bad\n" }),
    )
    .unwrap();
    assert_eq!(shared.swaps.load(Ordering::Relaxed), before + 1);
    assert!((run_through_last(&shared, 0.8) - 0.2).abs() < 1e-3);
    assert_eq!(reply["diagnostics"][0]["line"], 2);
    s.shutdown();
}

#[test]
fn disk_edits_are_picked_up_by_the_reload_check() {
    let dir = tempfile::tempdir().unwrap();
    let (s, shared) = service(dir.path());
    call(&s, "enable", json!({ "enabled": true })).unwrap();
    std::fs::write(dir.path().join("config/config.txt"), "Preamp: -6.0206 dB\n").unwrap();
    // The reload worker polls; wait for it instead of poking internals.
    for _ in 0..40 {
        if shared.swaps.load(Ordering::Relaxed) > 0 {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    assert!(shared.swaps.load(Ordering::Relaxed) >= 1);
    assert!((run_through_last(&shared, 0.8) - 0.4).abs() < 1e-3);
    s.shutdown();
}

#[test]
fn device_blocks_see_the_real_device_names() {
    let dir = tempfile::tempdir().unwrap();
    let (s, shared) = service(dir.path());
    call(&s, "config_write", json!({ "text": "Device: Headphones\nPreamp: -20 dB\nDevice: Fake Speakers\nPreamp: -6.0206 dB\n" })).unwrap();
    call(&s, "enable", json!({ "enabled": true })).unwrap();
    assert!((run_through_last(&shared, 0.8) - 0.4).abs() < 1e-3);
    s.shutdown();
}

#[test]
fn failing_to_start_is_reported_loudly_on_enable_and_softly_in_status() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = service_with(dir.path(), Some("no loopback device"));
    let err = call(&s, "enable", json!({ "enabled": true })).unwrap_err();
    assert_eq!(err, "no loopback device");
    let status = call(&s, "status", json!({})).unwrap();
    assert_eq!(status["running"], false);
    assert_eq!(status["error"], "no loopback device");
    assert_eq!(status["enabled"], true, "the preference is kept");
    s.shutdown();
}

#[test]
fn settings_are_validated_merged_and_persisted() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = service(dir.path());
    assert!(call(&s, "set_settings", json!({ "mode": "nonsense" })).is_err());
    assert!(call(&s, "set_settings", json!({ "prefill_ms": 1 })).is_err());
    assert!(call(&s, "set_settings", json!({ "bogus": 1 }))
        .unwrap_err()
        .contains("unknown setting"));
    assert!(call(&s, "set_settings", json!({ "config_file": "../x.txt" })).is_err());
    let status = call(
        &s,
        "set_settings",
        json!({ "prefill_ms": 40, "volume_percent": 25.0 }),
    )
    .unwrap();
    assert_eq!(status["settings"]["prefill_ms"], 40);
    s.shutdown();
    let (again, _) = service(dir.path());
    assert_eq!(
        call(&again, "settings", json!({})).unwrap()["volume_percent"],
        25.0
    );
    again.shutdown();
}

#[test]
fn corrupt_settings_are_kept_aside() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), "{not json").unwrap();
    let (s, _) = service(dir.path());
    let status = call(&s, "status", json!({})).unwrap();
    assert!(status["settings_error"]
        .as_str()
        .unwrap()
        .contains("corrupt"));
    assert!(dir.path().join("settings.json.corrupt").exists());
    s.shutdown();
}

#[test]
fn file_operations_stay_inside_the_configuration_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = service(dir.path());
    for bad in [
        "../escape.txt",
        "/etc/passwd",
        "a/../../b.txt",
        ".hidden",
        "",
    ] {
        assert!(
            call(&s, "config_write", json!({ "file": bad, "text": "x" })).is_err(),
            "{bad}"
        );
        assert!(
            call(&s, "config_read", json!({ "file": bad })).is_err(),
            "{bad}"
        );
    }
    call(
        &s,
        "config_write",
        json!({ "file": "rooms/den.txt", "text": "Preamp: -1 dB\n" }),
    )
    .unwrap();
    assert_eq!(
        call(&s, "config_read", json!({ "file": "rooms/den.txt" })).unwrap()["text"],
        "Preamp: -1 dB\n"
    );
    call(&s, "config_delete", json!({ "file": "rooms/den.txt" })).unwrap();
    assert!(call(&s, "config_delete", json!({ "file": "config.txt" })).is_err());
    assert!(call(
        &s,
        "config_write",
        json!({ "text": "x".repeat(MAX_CONFIG_BYTES + 1) })
    )
    .is_err());
    s.shutdown();
}

#[test]
fn editor_helpers_parse_render_and_validate() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = service(dir.path());
    let parsed = call(
        &s,
        "parse",
        json!({ "text": "Filter: ON PK Fc 100 Hz Gain 3 dB Q 2\n" }),
    )
    .unwrap();
    assert_eq!(parsed["items"][0]["kind"], "filter");
    let rendered = call(&s, "render", json!({ "items": parsed["items"] })).unwrap();
    assert_eq!(rendered["text"], "Filter: ON PK Fc 100 Hz Gain 3 dB Q 2\n");
    assert!(call(&s, "render", json!({ "items": [{ "kind": "nope" }] })).is_err());

    let ok = call(&s, "validate", json!({ "text": "Preamp: -3 dB\n" })).unwrap();
    assert_eq!(ok["ok"], true);
    let bad = call(&s, "validate", json!({ "text": "Filter: ON PK Fc 90000 Hz Gain 3 dB Q 2\nPreamp: x\nConvolution: missing.wav\n" })).unwrap();
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["diagnostics"].as_array().unwrap().len(), 3);
    s.shutdown();
}

#[test]
fn response_reports_per_channel_curves() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = service(dir.path());
    let r = call(&s, "response", json!({
        "text": "Channel: L\nPreamp: -3 dB\nFilter: ON PK Fc 1000 Hz Gain 6 dB Q 1\nChannel: R\nPreamp: 1 dB\n",
        "points": 64, "low": 100, "high": 10000
    })).unwrap();
    assert_eq!(r["frequencies"].as_array().unwrap().len(), 64);
    assert_eq!(r["channels"][0]["name"], "L");
    let left: Vec<f64> = r["channels"][0]["response_db"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert!(
        left.iter().cloned().fold(f64::MIN, f64::max) > 2.5,
        "bell on top of the preamp"
    );
    assert_eq!(r["channels"][1]["response_db"][0], 1.0);
    assert!(r["peak_db"].as_f64().unwrap() > 2.5);
    let mono = call(
        &s,
        "response",
        json!({ "text": "Channel: C\nPreamp: -3 dB\n", "channels": 1 }),
    )
    .unwrap();
    assert_eq!(mono["channels"][0]["name"], "C");
    s.shutdown();
}

#[test]
fn benchmark_reports_load_and_latency() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = service(dir.path());
    let r = call(&s, "benchmark", json!({ "text": "GraphicEQ: 20 3; 20000 -3\nFilter: ON PK Fc 1000 Hz Gain 3 dB Q 1\n", "seconds": 0.5 })).unwrap();
    assert!(r["cpu_percent"].as_f64().unwrap() > 0.0);
    assert!(r["realtime_factor"].as_f64().unwrap() > 1.0);
    assert!((r["latency_ms"].as_f64().unwrap() - 128.0 / 48.0).abs() < 1e-6);
    s.shutdown();
}

#[test]
fn catalog_lists_everything_the_language_supports() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = service(dir.path());
    let c = call(&s, "catalog", json!({})).unwrap();
    assert!(c["commands"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "VSTPlugin"));
    assert_eq!(c["channel_layouts"][1]["names"][1]["name"], "R");
    assert!(call(&s, "nope", json!({}))
        .unwrap_err()
        .contains("unknown method"));
    s.shutdown();
}
