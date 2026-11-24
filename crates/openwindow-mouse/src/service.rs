//! `mouse.*` JSON methods: settings persistence in front of a [`MouseBackend`].

use crate::backend::{system, MouseBackend};
use crate::model::{DragGesture, ModKey, ScrollMode, Settings, SystemAction, MAX_BUTTON};
use crate::store::Store;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const DEFAULT_CAPTURE_MS: u64 = 10_000;
const MIN_CAPTURE_MS: u64 = 1_000;
const MAX_CAPTURE_MS: u64 = 30_000;

struct State {
    settings: Settings,
    store: Store,
    /// Problems loading or saving `settings.json`.
    settings_error: Option<String>,
    /// Why the last `backend.apply` failed; the backend's own status takes precedence.
    apply_error: Option<String>,
}

pub struct MouseService {
    state: Mutex<State>,
    backend: Box<dyn MouseBackend>,
}

impl MouseService {
    /// The system backend, settings under the OpenWindow data directory.
    pub fn new() -> Self {
        Self::with_backend(openwindow_config::data_dir().join("mouse"), system())
    }

    /// Loads the saved settings from `dir` and applies them to `backend`.
    pub fn with_backend(dir: PathBuf, backend: Box<dyn MouseBackend>) -> Self {
        let store = Store::new(dir);
        let (settings, settings_error) = store.load();
        let apply_error = backend.apply(&settings).err();
        Self {
            state: Mutex::new(State {
                settings,
                store,
                settings_error,
                apply_error,
            }),
            backend,
        }
    }

    /// `None` when `method` is outside `mouse.*`.
    pub fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        let name = method.strip_prefix("mouse.")?;
        Some(self.dispatch(name, params))
    }

    /// Remove the tap and restore system pointer settings (settings are saved on every change).
    pub fn shutdown(&self) {
        self.backend.stop();
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn dispatch(&self, name: &str, params: &Value) -> Result<Value, String> {
        match name {
            "status" => Ok(self.status(&self.state())),
            "get" => to_json(&self.state().settings),
            "set" => {
                let settings = parse_settings(params)?;
                settings.validate()?;
                self.commit(settings)
            }
            "enable" => {
                let enabled = params
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or("params.enabled is required (a boolean)")?;
                let mut settings = self.state().settings.clone();
                settings.enabled = enabled;
                self.commit(settings)
            }
            "reset" => {
                let enabled = self.state().settings.enabled;
                self.commit(Settings {
                    enabled,
                    ..Settings::default()
                })
            }
            "capture_button" => {
                let timeout = capture_timeout(params)?;
                // No lock held: this blocks until the user presses a button.
                let captured = self.backend.capture_button(timeout)?;
                to_json(&captured)
            }
            "apps" => to_json(&self.backend.running_apps()?),
            "catalog" => Ok(catalog()),
            other => Err(format!("unknown method: mouse.{other}")),
        }
    }

    /// Save, apply, report. A save or apply failure is reported in status, not as an error:
    /// the request was valid.
    fn commit(&self, settings: Settings) -> Result<Value, String> {
        let mut state = self.state();
        state.settings_error = state.store.save(&settings).err().map(|e| e.to_string());
        state.apply_error = self.backend.apply(&settings).err();
        state.settings = settings;
        Ok(json!({ "settings": state.settings, "status": self.status(&state) }))
    }

    fn status(&self, state: &State) -> Value {
        let backend = self.backend.status();
        json!({
            "enabled": state.settings.enabled,
            "running": backend.running,
            "permission": backend.permission,
            "error": backend.error.or_else(|| state.apply_error.clone()),
            "settings_error": state.settings_error,
        })
    }
}

impl Default for MouseService {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MouseService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn to_json<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn parse_settings(params: &Value) -> Result<Settings, String> {
    if !params.is_object() {
        return Err("params must be a settings object".into());
    }
    serde_json::from_value(params.clone()).map_err(|e| e.to_string())
}

fn capture_timeout(params: &Value) -> Result<Duration, String> {
    let ms = match params.get("timeout_ms") {
        None | Some(Value::Null) => DEFAULT_CAPTURE_MS,
        Some(v) => v
            .as_u64()
            .ok_or("params.timeout_ms must be a non-negative number")?,
    };
    Ok(Duration::from_millis(
        ms.clamp(MIN_CAPTURE_MS, MAX_CAPTURE_MS),
    ))
}

// ------------------------------------------------------------------ catalog

const SYSTEM_ACTIONS: &[SystemAction] = &[
    SystemAction::MissionControl,
    SystemAction::AppExpose,
    SystemAction::ShowDesktop,
    SystemAction::Launchpad,
    SystemAction::SpaceLeft,
    SystemAction::SpaceRight,
    SystemAction::LookUp,
    SystemAction::SmartZoom,
    SystemAction::Back,
    SystemAction::Forward,
    SystemAction::ZoomIn,
    SystemAction::ZoomOut,
    SystemAction::NotificationCenter,
    SystemAction::ControlCenter,
    SystemAction::Spotlight,
    SystemAction::Siri,
    SystemAction::Dictation,
    SystemAction::EmojiPicker,
    SystemAction::Screenshot,
    SystemAction::LockScreen,
    SystemAction::PlayPause,
    SystemAction::NextTrack,
    SystemAction::PreviousTrack,
    SystemAction::VolumeUp,
    SystemAction::VolumeDown,
    SystemAction::Mute,
    SystemAction::BrightnessUp,
    SystemAction::BrightnessDown,
];

const DRAG_GESTURES: &[DragGesture] = &[
    DragGesture::ScrollAndNavigate,
    DragGesture::SpacesAndMissionControl,
    DragGesture::DesktopAndLaunchpad,
];

const SCROLL_MODES: &[ScrollMode] = &[
    ScrollMode::Horizontal,
    ScrollMode::Zoom,
    ScrollMode::Quick,
    ScrollMode::Precise,
];

const MODIFIERS: &[ModKey] = &[ModKey::Shift, ModKey::Control, ModKey::Alt, ModKey::Command];

// The matches are exhaustive on purpose: a new model variant fails to compile here until it
// has a label (and then must be added to the lists above).
fn system_action_label(a: SystemAction) -> &'static str {
    match a {
        SystemAction::MissionControl => "Mission Control",
        SystemAction::AppExpose => "App Exposé",
        SystemAction::ShowDesktop => "Show Desktop",
        SystemAction::Launchpad => "Launchpad",
        SystemAction::SpaceLeft => "Move left a Space",
        SystemAction::SpaceRight => "Move right a Space",
        SystemAction::LookUp => "Look up & data detectors",
        SystemAction::SmartZoom => "Smart zoom",
        SystemAction::Back => "Back",
        SystemAction::Forward => "Forward",
        SystemAction::ZoomIn => "Zoom in",
        SystemAction::ZoomOut => "Zoom out",
        SystemAction::NotificationCenter => "Notification Center",
        SystemAction::ControlCenter => "Control Center",
        SystemAction::Spotlight => "Spotlight",
        SystemAction::Siri => "Siri",
        SystemAction::Dictation => "Dictation",
        SystemAction::EmojiPicker => "Emoji & Symbols",
        SystemAction::Screenshot => "Screenshot of a selected area",
        SystemAction::LockScreen => "Lock screen",
        SystemAction::PlayPause => "Play / pause",
        SystemAction::NextTrack => "Next track",
        SystemAction::PreviousTrack => "Previous track",
        SystemAction::VolumeUp => "Volume up",
        SystemAction::VolumeDown => "Volume down",
        SystemAction::Mute => "Mute",
        SystemAction::BrightnessUp => "Brightness up",
        SystemAction::BrightnessDown => "Brightness down",
    }
}

fn drag_gesture_text(g: DragGesture) -> (&'static str, &'static str) {
    match g {
        DragGesture::ScrollAndNavigate => (
            "Scroll & navigate",
            "Drag to scroll in any direction, swipe between pages and use swipe gestures of apps, like a two-finger trackpad swipe",
        ),
        DragGesture::SpacesAndMissionControl => (
            "Spaces & Mission Control",
            "Drag left or right to switch Spaces, up for Mission Control, down for App Exposé, like a three-finger swipe",
        ),
        DragGesture::DesktopAndLaunchpad => (
            "Desktop & Launchpad",
            "Drag apart to show the Desktop, together to open Launchpad, like a pinch",
        ),
    }
}

fn scroll_mode_label(m: ScrollMode) -> &'static str {
    match m {
        ScrollMode::Horizontal => "Horizontal scroll",
        ScrollMode::Zoom => "Zoom",
        ScrollMode::Quick => "Quick scroll",
        ScrollMode::Precise => "Precise scroll",
    }
}

fn modifier_label(m: ModKey) -> &'static str {
    match m {
        ModKey::Shift => "Shift",
        ModKey::Control => "Control",
        ModKey::Alt => "Option",
        ModKey::Command => "Command",
    }
}

/// The serde id of an enum variant: what the wire uses.
fn id_of<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(id)) => id,
        _ => String::new(),
    }
}

fn entries<T: Copy + Serialize>(all: &[T], label: impl Fn(T) -> &'static str) -> Vec<Value> {
    all.iter()
        .map(|&v| json!({ "id": id_of(&v), "label": label(v) }))
        .collect()
}

fn button_name(button: u8) -> String {
    match button {
        0 => "Left button".into(),
        1 => "Right button".into(),
        2 => "Middle button".into(),
        n => format!("Button {}", n + 1),
    }
}

fn catalog() -> Value {
    let gestures: Vec<Value> = DRAG_GESTURES
        .iter()
        .map(|&g| {
            let (label, description) = drag_gesture_text(g);
            json!({ "id": id_of(&g), "label": label, "description": description })
        })
        .collect();
    let buttons: Map<String, Value> = (0..=MAX_BUTTON)
        .map(|b| (b.to_string(), Value::String(button_name(b))))
        .collect();
    json!({
        "system_actions": entries(SYSTEM_ACTIONS, system_action_label),
        "drag_gestures": gestures,
        "scroll_modes": entries(SCROLL_MODES, scroll_mode_label),
        "modifiers": entries(MODIFIERS, modifier_label),
        "button_names": buttons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{BackendStatus, CapturedButton, RunningApp};
    use std::sync::Arc;

    #[derive(Default)]
    struct Script {
        applied: Vec<Settings>,
        stopped: bool,
        apply_error: Option<String>,
        status_error: Option<String>,
        capture: Option<Result<CapturedButton, String>>,
        capture_timeouts: Vec<Duration>,
        apps: Vec<RunningApp>,
    }

    /// Shared with the test, which scripts and inspects it.
    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Script>>);

    impl Fake {
        fn script(&self) -> MutexGuard<'_, Script> {
            self.0.lock().unwrap()
        }
        fn service(&self, dir: &std::path::Path) -> MouseService {
            MouseService::with_backend(dir.to_path_buf(), Box::new(self.clone()))
        }
    }

    impl MouseBackend for Fake {
        fn apply(&self, settings: &Settings) -> Result<(), String> {
            let mut s = self.script();
            s.applied.push(settings.clone());
            s.apply_error.clone().map_or(Ok(()), Err)
        }
        fn status(&self) -> BackendStatus {
            let s = self.script();
            BackendStatus {
                running: s.applied.last().is_some_and(|a| a.enabled) && s.apply_error.is_none(),
                permission: true,
                error: s.status_error.clone(),
            }
        }
        fn capture_button(&self, timeout: Duration) -> Result<CapturedButton, String> {
            let mut s = self.script();
            s.capture_timeouts.push(timeout);
            s.capture.clone().unwrap_or_else(|| Err("timed out".into()))
        }
        fn running_apps(&self) -> Result<Vec<RunningApp>, String> {
            Ok(self.script().apps.clone())
        }
        fn stop(&self) {
            self.script().stopped = true;
        }
    }

    fn call(s: &MouseService, method: &str, params: Value) -> Result<Value, String> {
        s.handle(method, &params).expect("mouse method")
    }

    fn setup() -> (tempfile::TempDir, Fake, MouseService) {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let service = fake.service(dir.path());
        (dir, fake, service)
    }

    #[test]
    fn first_start_has_disabled_defaults_and_applies_them() {
        let (_dir, fake, s) = setup();
        let status = call(&s, "mouse.status", Value::Null).unwrap();
        assert_eq!(status["enabled"], false);
        assert_eq!(status["running"], false);
        assert_eq!(status["permission"], true);
        assert!(status["error"].is_null());
        assert!(status["settings_error"].is_null());
        let got: Settings =
            serde_json::from_value(call(&s, "mouse.get", Value::Null).unwrap()).unwrap();
        assert_eq!(got, Settings::default());
        assert_eq!(fake.script().applied, [Settings::default()]);
    }

    #[test]
    fn settings_persist_across_instances_and_are_applied_at_start() {
        let (dir, _fake, s) = setup();
        call(
            &s,
            "mouse.set",
            json!({ "enabled": true, "scroll": { "reverse_direction": true } }),
        )
        .unwrap();
        drop(s);
        let fake = Fake::default();
        let again = fake.service(dir.path());
        let got = call(&again, "mouse.get", Value::Null).unwrap();
        assert_eq!(got["enabled"], true);
        assert_eq!(got["scroll"]["reverse_direction"], true);
        let applied = fake.script().applied.clone();
        assert_eq!(applied.len(), 1);
        assert!(applied[0].enabled && applied[0].scroll.reverse_direction);
    }

    #[test]
    fn set_returns_settings_and_status_and_fills_defaults() {
        let (_dir, _fake, s) = setup();
        let out = call(&s, "mouse.set", json!({ "pointer": { "speed": 2.0 } })).unwrap();
        assert_eq!(out["settings"]["pointer"]["speed"], 2.0);
        assert_eq!(out["settings"]["scroll"]["smoothness"], "regular");
        assert_eq!(out["status"]["enabled"], false);
    }

    #[test]
    fn invalid_set_changes_nothing_and_never_reaches_the_backend() {
        let (dir, fake, s) = setup();
        let before = fake.script().applied.len();
        for bad in [
            json!({ "pointer": { "speed": 99.0 } }),
            json!({ "bogus": 1 }),
            json!({ "scroll": { "smoothness": "ludicrous" } }),
            json!([1]),
            Value::Null,
        ] {
            assert!(call(&s, "mouse.set", bad.clone()).is_err(), "{bad}");
        }
        assert!(call(&s, "mouse.set", json!({ "bogus": 1 }))
            .unwrap_err()
            .contains("bogus"));
        assert_eq!(fake.script().applied.len(), before);
        assert_eq!(
            call(&s, "mouse.get", Value::Null).unwrap(),
            serde_json::to_value(Settings::default()).unwrap()
        );
        assert!(!dir.path().join("settings.json").exists());
    }

    #[test]
    fn enable_and_reset_semantics() {
        let (_dir, _fake, s) = setup();
        assert!(call(&s, "mouse.enable", json!({})).is_err());
        let out = call(&s, "mouse.enable", json!({ "enabled": true })).unwrap();
        assert_eq!(out["settings"]["enabled"], true);
        assert_eq!(out["status"]["running"], true);

        call(
            &s,
            "mouse.set",
            json!({ "enabled": true, "scroll": { "speed": "high" } }),
        )
        .unwrap();
        let out = call(&s, "mouse.reset", Value::Null).unwrap();
        assert_eq!(out["settings"]["enabled"], true);
        assert_eq!(out["settings"]["scroll"]["speed"], "medium");

        let out = call(&s, "mouse.enable", json!({ "enabled": false })).unwrap();
        assert_eq!(out["settings"]["enabled"], false);
        let out = call(&s, "mouse.reset", Value::Null).unwrap();
        assert_eq!(out["settings"]["enabled"], false);
    }

    #[test]
    fn apply_failure_shows_in_status_but_set_succeeds() {
        let (_dir, fake, s) = setup();
        fake.script().apply_error = Some("no accessibility".into());
        let out = call(&s, "mouse.enable", json!({ "enabled": true })).unwrap();
        assert_eq!(out["settings"]["enabled"], true);
        assert_eq!(out["status"]["error"], "no accessibility");
        assert_eq!(out["status"]["running"], false);

        fake.script().apply_error = None;
        let out = call(&s, "mouse.enable", json!({ "enabled": true })).unwrap();
        assert!(out["status"]["error"].is_null());
    }

    #[test]
    fn backend_status_error_wins_over_the_apply_error() {
        let (_dir, fake, s) = setup();
        {
            let mut script = fake.script();
            script.apply_error = Some("apply".into());
            script.status_error = Some("tap lost".into());
        }
        let out = call(&s, "mouse.enable", json!({ "enabled": true })).unwrap();
        assert_eq!(out["status"]["error"], "tap lost");
    }

    #[test]
    fn corrupt_file_is_reported_and_defaults_used() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("settings.json"), b"{nope").unwrap();
        let fake = Fake::default();
        let s = fake.service(dir.path());
        let status = call(&s, "mouse.status", Value::Null).unwrap();
        assert!(status["settings_error"]
            .as_str()
            .unwrap()
            .contains("invalid"));
        assert!(dir.path().join("settings.json.corrupt").exists());
        assert_eq!(fake.script().applied, [Settings::default()]);
    }

    #[test]
    fn capture_clamps_the_timeout_and_passes_errors_through() {
        let (_dir, fake, s) = setup();
        fake.script().capture = Some(Ok(CapturedButton {
            button: 4,
            modifiers: vec![ModKey::Shift],
        }));
        let out = call(&s, "mouse.capture_button", json!({})).unwrap();
        assert_eq!(out, json!({ "button": 4, "modifiers": ["shift"] }));
        call(&s, "mouse.capture_button", json!({ "timeout_ms": 5 })).unwrap();
        call(&s, "mouse.capture_button", json!({ "timeout_ms": 999_999 })).unwrap();
        call(&s, "mouse.capture_button", json!({ "timeout_ms": 2500 })).unwrap();
        assert_eq!(
            fake.script().capture_timeouts,
            [10_000, 1_000, 30_000, 2_500].map(Duration::from_millis)
        );
        assert!(call(&s, "mouse.capture_button", json!({ "timeout_ms": "x" })).is_err());

        fake.script().capture = Some(Err("permission denied".into()));
        assert_eq!(
            call(&s, "mouse.capture_button", Value::Null).unwrap_err(),
            "permission denied"
        );
    }

    #[test]
    fn apps_come_from_the_backend() {
        let (_dir, fake, s) = setup();
        fake.script().apps = vec![RunningApp {
            bundle_id: "com.apple.finder".into(),
            name: "Finder".into(),
        }];
        assert_eq!(
            call(&s, "mouse.apps", Value::Null).unwrap(),
            json!([{ "bundle_id": "com.apple.finder", "name": "Finder" }])
        );
    }

    #[test]
    fn other_namespaces_are_not_handled_and_unknown_methods_fail() {
        let (_dir, _fake, s) = setup();
        assert!(s.handle("clipboard.list", &Value::Null).is_none());
        assert!(call(&s, "mouse.nope", Value::Null)
            .unwrap_err()
            .contains("unknown method"));
    }

    #[test]
    fn shutdown_stops_the_backend() {
        let (_dir, fake, s) = setup();
        s.shutdown();
        assert!(fake.script().stopped);
    }

    #[test]
    fn catalog_ids_match_the_wire_names_and_have_labels() {
        fn check<
            T: Copy + Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
        >(
            all: &[T],
            listed: &Value,
        ) {
            let listed = listed.as_array().unwrap();
            assert_eq!(listed.len(), all.len());
            for (variant, entry) in all.iter().zip(listed) {
                let id = entry["id"].as_str().unwrap();
                assert!(!entry["label"].as_str().unwrap().is_empty());
                let parsed: T = serde_json::from_value(json!(id)).unwrap();
                assert_eq!(&parsed, variant);
            }
            let mut ids: Vec<_> = listed.iter().map(|e| e["id"].to_string()).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), all.len());
        }
        let c = call(
            &MouseService::with_backend(
                tempfile::tempdir().unwrap().path().to_path_buf(),
                Box::new(Fake::default()),
            ),
            "mouse.catalog",
            Value::Null,
        )
        .unwrap();
        check(SYSTEM_ACTIONS, &c["system_actions"]);
        check(SCROLL_MODES, &c["scroll_modes"]);
        check(MODIFIERS, &c["modifiers"]);
        check(DRAG_GESTURES, &c["drag_gestures"]);
        for g in c["drag_gestures"].as_array().unwrap() {
            assert!(!g["description"].as_str().unwrap().is_empty());
        }
        let names = c["button_names"].as_object().unwrap();
        assert_eq!(names.len(), usize::from(MAX_BUTTON) + 1);
        assert_eq!(names["0"], "Left button");
        assert_eq!(names["3"], "Button 4");
    }
}
