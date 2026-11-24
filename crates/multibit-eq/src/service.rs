//! `eq.*` JSON methods: settings, configuration files, live reload and analysis in front of an
//! audio [`Backend`].

use crate::audio::{self, AudioEngine, DeviceList, Format, Selection, Stats};
use crate::model;
use crate::pipeline::{self, BuildOptions, Pipeline};
use crate::registry;
use crate::script::{self, channel_names, Context, DeviceInfo, Diagnostic, Severity, Stage, Step};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const MAIN_CONFIG: &str = "config.txt";
const RELOAD_INTERVAL: Duration = Duration::from_millis(500);
const MAX_CONFIG_BYTES: usize = 1 << 20;

const DEFAULT_CONFIG: &str = "\
# MultiBit Equalizer: main configuration (Equalizer APO file format).
# Lines are `Command: Parameters`; everything else is ignored.
# Changes are applied as soon as the file is saved.
Preamp: 0 dB
Include: example.txt
";

const EXAMPLE_CONFIG: &str = "\
# Example filters: remove the leading # to try one.
#Filter: ON PK Fc 100 Hz Gain 3 dB Q 1.0
#Filter: ON HS Fc 8000 Hz Gain -2 dB Q 0.7
#GraphicEQ: 25 4; 100 2; 1000 0; 8000 -1; 16000 2
";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    /// Device the system audio is routed into; `None` is the default input.
    pub input: Option<String>,
    /// Device that plays the processed audio; `None` is the default output.
    pub output: Option<String>,
    /// `playback`: pre-mix and post-mix commands run. `capture`: capture commands run.
    pub mode: String,
    /// Jitter buffer between the two device clocks.
    pub prefill_ms: u32,
    /// Playback volume the `LoudnessCorrection` command compensates for.
    pub volume_percent: f64,
    /// Main configuration file, relative to the configuration folder.
    pub config_file: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            input: None,
            output: None,
            mode: "playback".into(),
            prefill_ms: 20,
            volume_percent: 100.0,
            config_file: MAIN_CONFIG.into(),
        }
    }
}

impl Settings {
    fn validate(&self) -> Result<(), String> {
        if self.mode != "playback" && self.mode != "capture" {
            return Err("mode must be playback or capture".into());
        }
        if !(5..=500).contains(&self.prefill_ms) {
            return Err("prefill_ms must be between 5 and 500".into());
        }
        if !(0.0..=100.0).contains(&self.volume_percent) {
            return Err("volume_percent must be between 0 and 100".into());
        }
        relative_path(&self.config_file).map(|_| ())
    }

    fn volume_db(&self) -> f64 {
        if self.volume_percent <= 0.1 {
            -60.0
        } else {
            20.0 * (self.volume_percent / 100.0).log10()
        }
    }

    fn stages(&self) -> &'static [Stage] {
        if self.mode == "capture" {
            &[Stage::Capture]
        } else {
            &[Stage::PreMix, Stage::PostMix]
        }
    }
}

/// A rejected path names a problem; an accepted one stays inside the configuration folder.
fn relative_path(path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    let ok = !path.is_empty()
        && p.components()
            .all(|c| matches!(c, Component::Normal(n) if !n.to_string_lossy().starts_with('.')));
    if ok {
        Ok(p.to_path_buf())
    } else {
        Err(format!(
            "'{path}' must be a relative path inside the configuration folder"
        ))
    }
}

/// What the service needs from the audio layer; tests substitute a fake.
pub trait Backend: Send + Sync {
    fn devices(&self) -> DeviceList;
    /// Opens the devices and starts relaying with the pipeline `build` returns.
    fn start(
        &self,
        selection: &Selection,
        build: &mut dyn FnMut(&Format) -> Pipeline,
    ) -> Result<Box<dyn Session>, String>;
}

pub trait Session: Send {
    fn format(&self) -> &Format;
    fn stats(&self) -> Arc<Stats>;
    fn swap(&self, pipeline: Pipeline);
}

pub struct SystemBackend;

struct SystemSession(AudioEngine);

impl Session for SystemSession {
    fn format(&self) -> &Format {
        &self.0.format
    }
    fn stats(&self) -> Arc<Stats> {
        Arc::clone(&self.0.stats)
    }
    fn swap(&self, pipeline: Pipeline) {
        self.0.swap_pipeline(pipeline);
    }
}

impl Backend for SystemBackend {
    fn devices(&self) -> DeviceList {
        audio::list_devices()
    }

    fn start(
        &self,
        selection: &Selection,
        build: &mut dyn FnMut(&Format) -> Pipeline,
    ) -> Result<Box<dyn Session>, String> {
        let format = audio::probe(selection)?;
        let pipeline = build(&format);
        let engine = AudioEngine::start(selection, move |_| pipeline)?;
        Ok(Box::new(SystemSession(engine)))
    }
}

/// A compiled configuration for one format.
struct Compiled {
    steps: Vec<Step>,
    diagnostics: Vec<Diagnostic>,
    files: BTreeMap<PathBuf, Option<SystemTime>>,
}

struct Running {
    session: Box<dyn Session>,
    steps: Vec<Step>,
    watched: BTreeMap<PathBuf, Option<SystemTime>>,
    volume_db: f64,
    latency_samples: usize,
    last_check: Instant,
}

struct State {
    settings: Settings,
    running: Option<Running>,
    /// Problems from the last compile/build, shown in status.
    diagnostics: Vec<Diagnostic>,
    error: Option<String>,
    settings_error: Option<String>,
}

struct Inner {
    dir: PathBuf,
    backend: Box<dyn Backend>,
    state: Mutex<State>,
    stop: AtomicBool,
}

pub struct EqService {
    inner: Arc<Inner>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
}

impl EqService {
    pub fn new() -> Self {
        Self::with_backend(
            multibit_config::data_dir().join("eq"),
            Box::new(SystemBackend),
        )
    }

    pub fn with_backend(dir: PathBuf, backend: Box<dyn Backend>) -> Self {
        let (settings, settings_error) = load_settings(&dir);
        let inner = Arc::new(Inner {
            dir,
            backend,
            state: Mutex::new(State {
                settings,
                running: None,
                diagnostics: Vec::new(),
                error: None,
                settings_error,
            }),
            stop: AtomicBool::new(false),
        });
        inner.seed_config();
        inner.apply();
        let weak = Arc::downgrade(&inner);
        let worker = thread::Builder::new()
            .name("multibit-eq-reload".into())
            .spawn(move || reload_loop(weak))
            .ok();
        Self {
            inner,
            worker: Mutex::new(worker),
        }
    }

    /// `None` when `method` is outside `eq.*`.
    pub fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        let name = method.strip_prefix("eq.")?;
        Some(self.inner.dispatch(name, params))
    }

    pub fn shutdown(&self) {
        self.inner.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = worker.join();
        }
        self.inner.state().running = None;
    }
}

impl Default for EqService {
    fn default() -> Self {
        Self::new()
    }
}

fn reload_loop(inner: Weak<Inner>) {
    loop {
        thread::sleep(RELOAD_INTERVAL);
        let Some(inner) = inner.upgrade() else { return };
        if inner.stop.load(Ordering::Relaxed) {
            return;
        }
        inner.reload_if_changed();
    }
}

fn load_settings(dir: &Path) -> (Settings, Option<String>) {
    let path = dir.join("settings.json");
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Settings::default(), None),
        Err(e) => {
            return (
                Settings::default(),
                Some(format!("cannot read {}: {e}", path.display())),
            )
        }
    };
    match serde_json::from_slice::<Settings>(&bytes)
        .map_err(|e| e.to_string())
        .and_then(|s| s.validate().map(|()| s))
    {
        Ok(s) => (s, None),
        Err(e) => {
            let aside = path.with_extension("json.corrupt");
            let _ = fs::rename(&path, &aside);
            (
                Settings::default(),
                Some(format!(
                    "settings were invalid ({e}); kept as {}",
                    aside.display()
                )),
            )
        }
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)
}

fn mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn config_dir(&self) -> PathBuf {
        self.dir.join("config")
    }

    fn plugin_dir(&self) -> PathBuf {
        self.dir.join("VSTPlugins")
    }

    fn seed_config(&self) {
        let dir = self.config_dir();
        if dir.join(MAIN_CONFIG).exists() {
            return;
        }
        let _ = write_atomic(&dir.join(MAIN_CONFIG), DEFAULT_CONFIG.as_bytes());
        let _ = write_atomic(&dir.join("example.txt"), EXAMPLE_CONFIG.as_bytes());
    }

    fn file_path(&self, rel: &str) -> Result<PathBuf, String> {
        Ok(self.config_dir().join(relative_path(rel)?))
    }

    fn device_info(settings: &Settings, format: &Format) -> DeviceInfo {
        let capture = settings.mode == "capture";
        DeviceInfo {
            name: if capture {
                &format.input_name
            } else {
                &format.output_name
            }
            .clone(),
            connection: format.host.clone(),
            guid: if capture {
                &format.input_id
            } else {
                &format.output_id
            }
            .clone(),
        }
    }

    /// Compile the main file for every stage the mode runs.
    fn compile(
        &self,
        settings: &Settings,
        device: &DeviceInfo,
        rate: u32,
        channels: usize,
    ) -> Compiled {
        let registry = registry::system();
        let main = self
            .file_path(&settings.config_file)
            .unwrap_or_else(|_| self.config_dir().join(MAIN_CONFIG));
        let mut steps = Vec::new();
        let mut diagnostics: Vec<Diagnostic> = Vec::new();
        let mut files = BTreeMap::new();
        for stage in settings.stages() {
            let ctx = Context {
                device: device.clone(),
                sample_rate: rate,
                channels,
                stage: *stage,
            };
            let program = script::compile_file(&main, &ctx, registry.as_ref());
            steps.extend(program.steps);
            for d in program.diagnostics {
                if !diagnostics.contains(&d) {
                    diagnostics.push(d);
                }
            }
            for f in program.files {
                let time = mtime(&f);
                files.insert(f, time);
            }
        }
        Compiled {
            steps,
            diagnostics,
            files,
        }
    }

    fn build(
        &self,
        settings: &Settings,
        compiled: &Compiled,
        format: &Format,
    ) -> (Pipeline, Vec<Diagnostic>) {
        let plugin_dir = self.plugin_dir();
        let options = BuildOptions {
            volume_db: settings.volume_db(),
            plugin_dir: &plugin_dir,
        };
        Pipeline::build(
            &compiled.steps,
            format.sample_rate,
            format.in_channels,
            &options,
        )
    }

    /// (Re)start the relay to match the settings.
    fn apply(&self) {
        let mut state = self.state();
        state.running = None;
        state.error = None;
        state.diagnostics.clear();
        if !state.settings.enabled {
            return;
        }
        let settings = state.settings.clone();
        let selection = Selection {
            input: settings.input.clone(),
            output: settings.output.clone(),
            prefill_ms: settings.prefill_ms,
        };
        let mut captured: Option<(Compiled, Vec<Diagnostic>, usize)> = None;
        let mut build = |format: &Format| {
            let device = Self::device_info(&settings, format);
            let compiled = self.compile(&settings, &device, format.sample_rate, format.in_channels);
            let (pipeline, build_diagnostics) = self.build(&settings, &compiled, format);
            let latency = pipeline.latency_samples();
            captured = Some((compiled, build_diagnostics, latency));
            pipeline
        };
        match self.backend.start(&selection, &mut build) {
            Ok(session) => {
                let Some((compiled, build_diagnostics, latency)) = captured else {
                    state.error = Some("the audio backend did not build a pipeline".into());
                    return;
                };
                state.diagnostics = compiled.diagnostics;
                state.diagnostics.extend(build_diagnostics);
                state.running = Some(Running {
                    session,
                    steps: compiled.steps,
                    watched: compiled.files,
                    volume_db: settings.volume_db(),
                    latency_samples: latency,
                    last_check: Instant::now(),
                });
            }
            Err(e) => state.error = Some(e),
        }
    }

    /// Rebuild the chain when a watched file changed or an expression now evaluates differently
    /// (for example a registry value), keeping the audio streams open.
    fn reload_if_changed(&self) {
        let mut state = self.state();
        let settings = state.settings.clone();
        let Some(running) = state.running.as_mut() else {
            return;
        };
        if running.last_check.elapsed() < RELOAD_INTERVAL {
            return;
        }
        running.last_check = Instant::now();
        let files_changed = running.watched.iter().any(|(p, t)| mtime(p) != *t);
        let format = running.session.format().clone();
        let device = Self::device_info(&settings, &format);
        let compiled = self.compile(&settings, &device, format.sample_rate, format.in_channels);
        if !files_changed
            && compiled.steps == running.steps
            && running.volume_db == settings.volume_db()
        {
            return;
        }
        let (pipeline, build_diagnostics) = self.build(&settings, &compiled, &format);
        running.latency_samples = pipeline.latency_samples();
        running.session.swap(pipeline);
        running.steps = compiled.steps;
        running.watched = compiled.files;
        running.volume_db = settings.volume_db();
        state.diagnostics = compiled.diagnostics;
        state.diagnostics.extend(build_diagnostics);
    }

    fn commit(&self, settings: Settings) -> Result<Value, String> {
        settings.validate()?;
        let saved = serde_json::to_vec_pretty(&settings)
            .map_err(|e| e.to_string())
            .and_then(|b| {
                write_atomic(&self.dir.join("settings.json"), &b).map_err(|e| e.to_string())
            });
        {
            let mut state = self.state();
            let changed = state.settings != settings;
            state.settings_error = saved.err().map(|e| format!("cannot save settings: {e}"));
            state.settings = settings;
            drop(state);
            if changed {
                self.apply();
            }
        }
        Ok(self.status())
    }

    fn status(&self) -> Value {
        let state = self.state();
        let settings = &state.settings;
        let mut value = json!({
            "enabled": settings.enabled,
            "running": state.running.is_some(),
            "error": state.error,
            "settings_error": state.settings_error,
            "settings": settings,
            "config_dir": self.config_dir(),
            "diagnostics": state.diagnostics,
            "platform": platform_note(),
        });
        if let Some(running) = &state.running {
            let format = running.session.format();
            let stats = running.session.stats();
            let rate = f64::from(format.sample_rate);
            let peaks: Vec<f64> = stats
                .take_peaks(format.in_channels)
                .into_iter()
                .map(|p| {
                    if p <= 1e-6 {
                        -120.0
                    } else {
                        20.0 * f64::from(p).log10()
                    }
                })
                .collect();
            value["format"] = json!(format);
            value["pipeline_latency_ms"] = json!(running.latency_samples as f64 / rate * 1000.0);
            value["buffer_ms"] = json!(settings.prefill_ms);
            value["steps"] = json!(running.steps.len());
            value["stats"] = json!({
                "underruns": stats.underruns.load(Ordering::Relaxed),
                "trims": stats.trims.load(Ordering::Relaxed),
                "load_percent": f64::from(stats.load_permille.load(Ordering::Relaxed)) / 10.0,
                "peaks_db": peaks,
            });
        }
        value
    }

    fn dispatch(&self, name: &str, params: &Value) -> Result<Value, String> {
        match name {
            "status" => Ok(self.status()),
            "devices" => Ok(json!(self.backend.devices())),
            "settings" => Ok(json!(self.state().settings)),
            "set_settings" => {
                let mut merged =
                    serde_json::to_value(&self.state().settings).map_err(|e| e.to_string())?;
                let patch = params.as_object().ok_or("params must be an object")?;
                for (key, value) in patch {
                    if merged.get(key).is_none() {
                        return Err(format!("unknown setting '{key}'"));
                    }
                    merged[key] = value.clone();
                }
                let settings: Settings =
                    serde_json::from_value(merged).map_err(|e| e.to_string())?;
                self.commit(settings)
            }
            "enable" => {
                let enabled = params
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or("params.enabled is required (a boolean)")?;
                let mut settings = self.state().settings.clone();
                settings.enabled = enabled;
                let status = self.commit(settings)?;
                // Starting fails soft (status.error); an explicit enable should fail loud.
                if enabled {
                    if let Some(error) = status.get("error").and_then(Value::as_str) {
                        return Err(error.to_string());
                    }
                }
                Ok(status)
            }
            "config_files" => self.list_files(),
            "config_read" => self.read_file(params),
            "config_write" => self.write_file(params),
            "config_delete" => self.delete_file(params),
            "validate" => self.validate(params),
            "parse" => {
                let text = text_param(params)?;
                Ok(json!({ "items": model::parse(text) }))
            }
            "render" => {
                let items: Vec<model::Item> = serde_json::from_value(
                    params
                        .get("items")
                        .cloned()
                        .ok_or("params.items is required")?,
                )
                .map_err(|e| format!("invalid items: {e}"))?;
                Ok(json!({ "text": model::render(&items) }))
            }
            "response" => self.response(params),
            "benchmark" => self.benchmark(params),
            "catalog" => Ok(catalog()),
            other => Err(format!("unknown method: eq.{other}")),
        }
    }

    fn list_files(&self) -> Result<Value, String> {
        fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<Value>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let path = entry.path();
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                if path.is_dir() {
                    if depth < 4 {
                        walk(root, &path, depth + 1, out);
                    }
                } else if let Ok(rel) = path.strip_prefix(root) {
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    out.push(
                        json!({ "file": rel.to_string_lossy().replace('\\', "/"), "size": size }),
                    );
                }
            }
        }
        let root = self.config_dir();
        let mut files = Vec::new();
        walk(&root, &root, 0, &mut files);
        Ok(json!({ "dir": root, "main": self.state().settings.config_file, "files": files }))
    }

    fn file_param(&self, params: &Value) -> String {
        params
            .get("file")
            .and_then(Value::as_str)
            .map_or_else(|| self.state().settings.config_file.clone(), str::to_string)
    }

    fn read_file(&self, params: &Value) -> Result<Value, String> {
        let file = self.file_param(params);
        let path = self.file_path(&file)?;
        let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {file}: {e}"))?;
        Ok(json!({ "file": file, "text": text, "items": model::parse(&text) }))
    }

    fn write_file(&self, params: &Value) -> Result<Value, String> {
        let file = self.file_param(params);
        let path = self.file_path(&file)?;
        let text = if let Some(items) = params.get("items") {
            let items: Vec<model::Item> =
                serde_json::from_value(items.clone()).map_err(|e| format!("invalid items: {e}"))?;
            model::render(&items)
        } else {
            text_param(params)?.to_string()
        };
        if text.len() > MAX_CONFIG_BYTES {
            return Err("configuration is larger than 1 MiB".into());
        }
        write_atomic(&path, text.as_bytes()).map_err(|e| format!("cannot write {file}: {e}"))?;
        // The reload loop would notice within half a second; apply now so the reply is current.
        {
            let mut state = self.state();
            if let Some(running) = state.running.as_mut() {
                running.last_check = Instant::now() - RELOAD_INTERVAL;
            }
        }
        self.reload_if_changed();
        Ok(json!({ "file": file, "diagnostics": self.state().diagnostics }))
    }

    fn delete_file(&self, params: &Value) -> Result<Value, String> {
        let file = params
            .get("file")
            .and_then(Value::as_str)
            .ok_or("params.file is required")?;
        if file == self.state().settings.config_file {
            return Err("the main configuration file cannot be deleted".into());
        }
        let path = self.file_path(file)?;
        fs::remove_file(&path).map_err(|e| format!("cannot delete {file}: {e}"))?;
        Ok(Value::Null)
    }

    /// Format used for offline work: the running format, else what the params ask for.
    fn offline_format(&self, params: &Value) -> (u32, usize, DeviceInfo) {
        let state = self.state();
        let (rate, channels, device) = match &state.running {
            Some(r) => {
                let f = r.session.format();
                (
                    f.sample_rate,
                    f.in_channels,
                    Self::device_info(&state.settings, f),
                )
            }
            None => (48_000, 2, DeviceInfo::default()),
        };
        let rate = params
            .get("sample_rate")
            .and_then(Value::as_u64)
            .map_or(rate, |v| v.clamp(8_000, 384_000) as u32);
        let channels = params
            .get("channels")
            .and_then(Value::as_u64)
            .map_or(channels, |v| v.clamp(1, 8) as usize);
        let device = params
            .get("device")
            .and_then(Value::as_str)
            .map_or(device, |name| DeviceInfo {
                name: name.to_string(),
                ..DeviceInfo::default()
            });
        (rate, channels, device)
    }

    /// Compile `params.text` (unsaved editor contents) or the named file.
    fn compile_param(
        &self,
        params: &Value,
        rate: u32,
        channels: usize,
        device: &DeviceInfo,
    ) -> Result<Compiled, String> {
        let settings = self.state().settings.clone();
        if let Some(text) = params.get("text").and_then(Value::as_str) {
            let file = self.file_param(params);
            let registry = registry::system();
            let base = self
                .file_path(&file)?
                .parent()
                .map_or_else(|| self.config_dir(), Path::to_path_buf);
            let mut steps = Vec::new();
            let mut diagnostics = Vec::new();
            for stage in settings.stages() {
                let ctx = Context {
                    device: device.clone(),
                    sample_rate: rate,
                    channels,
                    stage: *stage,
                };
                let program = script::compile_text(text, &base, &file, &ctx, registry.as_ref());
                steps.extend(program.steps);
                for d in program.diagnostics {
                    if !diagnostics.contains(&d) {
                        diagnostics.push(d);
                    }
                }
            }
            return Ok(Compiled {
                steps,
                diagnostics,
                files: BTreeMap::new(),
            });
        }
        let mut for_file = settings;
        for_file.config_file = self.file_param(params);
        relative_path(&for_file.config_file)?;
        Ok(self.compile(&for_file, device, rate, channels))
    }

    fn validate(&self, params: &Value) -> Result<Value, String> {
        let (rate, channels, device) = self.offline_format(params);
        let compiled = self.compile_param(params, rate, channels, &device)?;
        let (_, build) = self.build(
            &self.state().settings.clone(),
            &compiled,
            &Format {
                host: String::new(),
                input_id: String::new(),
                input_name: String::new(),
                output_id: String::new(),
                output_name: String::new(),
                sample_rate: rate,
                in_channels: channels,
                out_channels: channels,
            },
        );
        let mut diagnostics = compiled.diagnostics;
        diagnostics.extend(build);
        let ok = !diagnostics.iter().any(|d| d.severity == Severity::Error);
        Ok(json!({ "ok": ok, "steps": compiled.steps.len(), "diagnostics": diagnostics }))
    }

    fn response(&self, params: &Value) -> Result<Value, String> {
        let (rate, channels, device) = self.offline_format(params);
        let compiled = self.compile_param(params, rate, channels, &device)?;
        let number =
            |key: &str, default: f64| params.get(key).and_then(Value::as_f64).unwrap_or(default);
        let low = number("low", 20.0).clamp(1.0, 20_000.0);
        let high = number("high", 20_000.0).clamp(low + 1.0, f64::from(rate) / 2.0);
        let points = params
            .get("points")
            .and_then(Value::as_u64)
            .map_or(256, |p| p.clamp(8, 4096) as usize);
        let freqs = pipeline::log_frequencies(low, high, points);
        let settings = self.state().settings.clone();
        let plugin_dir = self.plugin_dir();
        let options = BuildOptions {
            volume_db: settings.volume_db(),
            plugin_dir: &plugin_dir,
        };
        let curves = pipeline::response(&compiled.steps, rate, channels, &freqs, &options)?;
        let names = channel_names(channels);
        let peak = curves
            .iter()
            .flatten()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let channel_list: Vec<Value> = curves
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let name = names
                    .iter()
                    .find(|(_, n)| *n == i + 1)
                    .map_or_else(|| (i + 1).to_string(), |(n, _)| (*n).to_string());
                json!({ "index": i + 1, "name": name, "response_db": c })
            })
            .collect();
        Ok(json!({
            "sample_rate": rate,
            "frequencies": freqs,
            "channels": channel_list,
            "peak_db": peak,
            "diagnostics": compiled.diagnostics,
        }))
    }

    /// Runs the configuration over noise and reports CPU load and latency.
    fn benchmark(&self, params: &Value) -> Result<Value, String> {
        let (rate, channels, device) = self.offline_format(params);
        let seconds = params
            .get("seconds")
            .and_then(Value::as_f64)
            .unwrap_or(2.0)
            .clamp(0.1, 30.0);
        let settings = self.state().settings.clone();
        let compiled = self.compile_param(params, rate, channels, &device)?;
        let format = Format {
            host: String::new(),
            input_id: String::new(),
            input_name: String::new(),
            output_id: String::new(),
            output_name: String::new(),
            sample_rate: rate,
            in_channels: channels,
            out_channels: channels,
        };
        let init = Instant::now();
        let (mut pipeline, diagnostics) = self.build(&settings, &compiled, &format);
        let init_ms = init.elapsed().as_secs_f64() * 1000.0;
        let frames_total = (f64::from(rate) * seconds) as usize;
        let block = 480usize;
        let mut buffer = vec![0.0f32; block * channels];
        let mut seed = 0x9E37_79B9u32;
        let mut elapsed = Duration::ZERO;
        let mut done = 0;
        while done < frames_total {
            for s in &mut buffer {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *s = (seed >> 8) as f32 / (1 << 24) as f32 * 0.2 - 0.1;
            }
            let start = Instant::now();
            pipeline.process(&mut buffer);
            elapsed += start.elapsed();
            done += block;
        }
        let audio_seconds = done as f64 / f64::from(rate);
        Ok(json!({
            "sample_rate": rate,
            "channels": channels,
            "init_ms": init_ms,
            "cpu_percent": elapsed.as_secs_f64() / audio_seconds * 100.0,
            "realtime_factor": audio_seconds / elapsed.as_secs_f64().max(1e-9),
            "latency_ms": pipeline.latency_samples() as f64 / f64::from(rate) * 1000.0,
            "steps": compiled.steps.len(),
            "diagnostics": diagnostics,
        }))
    }
}

fn text_param(params: &Value) -> Result<&str, String> {
    params
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| "params.text is required (a string)".to_string())
}

fn platform_note() -> &'static str {
    if cfg!(target_os = "macos") {
        "Route system audio into a loopback device (for example BlackHole) and select it as the input."
    } else if cfg!(windows) {
        "Route system audio into a virtual cable (for example VB-Cable) and select it as the input."
    } else {
        "Create a null sink (pactl load-module module-null-sink) and select its monitor as the input."
    }
}

/// Static reference data for editors and the CLI.
fn catalog() -> Value {
    let layouts: Vec<Value> = [1usize, 2, 4, 6, 8]
        .iter()
        .map(|n| {
            json!({
                "channels": n,
                "names": channel_names(*n).iter().map(|(name, index)| json!({ "name": name, "index": index })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "filter_types": [
            { "type": "PK", "name": "Peaking", "params": ["fc", "gain", "q|bw_oct"], "aliases": ["PEQ", "Modal"] },
            { "type": "LP", "name": "Low-pass", "params": ["fc", "q?"], "aliases": ["LPQ"] },
            { "type": "HP", "name": "High-pass", "params": ["fc", "q?"], "aliases": ["HPQ"] },
            { "type": "BP", "name": "Band-pass", "params": ["fc", "q?"] },
            { "type": "LS", "name": "Low shelf", "params": ["fc", "gain", "q?"], "aliases": ["LSC"] },
            { "type": "HS", "name": "High shelf", "params": ["fc", "gain", "q?"], "aliases": ["HSC"] },
            { "type": "LS 6dB", "name": "Low shelf, 6 dB/oct", "params": ["fc", "gain"] },
            { "type": "LS 12dB", "name": "Low shelf, 12 dB/oct", "params": ["fc", "gain"] },
            { "type": "HS 6dB", "name": "High shelf, 6 dB/oct", "params": ["fc", "gain"] },
            { "type": "HS 12dB", "name": "High shelf, 12 dB/oct", "params": ["fc", "gain"] },
            { "type": "NO", "name": "Notch", "params": ["fc", "q?"] },
            { "type": "AP", "name": "All-pass", "params": ["fc", "q"] },
            { "type": "IIR", "name": "Custom coefficients", "params": ["order", "coefficients"] },
        ],
        "commands": [
            "Preamp", "Filter", "Delay", "Copy", "GraphicEQ", "Convolution", "VSTPlugin",
            "LoudnessCorrection", "Include", "Device", "Channel", "Stage", "Eval", "If",
            "ElseIf", "Else", "EndIf",
        ],
        "channel_layouts": layouts,
        "stages": ["pre-mix", "post-mix", "capture"],
        "constants": [
            "e", "pi", "inputChannelCount", "outputChannelCount", "sampleRate", "deviceName",
            "connectionName", "deviceGuid", "stage",
        ],
        "functions": [
            "abs", "sin", "cos", "tan", "sinh", "cosh", "tanh", "ln", "log", "log10", "exp", "sqrt",
            "min", "max", "sum", "str2dbl", "strlen", "tolower", "toupper", "sizeof",
            "regexSearch", "regexReplace", "readRegString", "readRegDWORD",
        ],
    })
}

#[cfg(test)]
mod tests;
