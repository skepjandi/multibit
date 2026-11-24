//! `openwindow mouse ...`: thin client of the `mouse.*` methods. Edits are get -> modify -> set
//! on the whole settings object; the daemon validates before saving.

use clap::{Args, Subcommand, ValueEnum};
use openwindow_mouse::{
    Action, AppProfile, DragGesture, ModKey, Remap, ScrollMode, ScrollPatch, ScrollSettings,
    ScrollSpeed, Settings, Smoothness, SystemAction, Trigger,
};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

/// How the CLI reaches the daemon (`call` in `main.rs`; a fake in the tests).
pub type Call<'a> = &'a dyn Fn(&str, Value) -> Result<Value, String>;

#[derive(Subcommand)]
pub enum MouseAction {
    /// Whether it is on, running, has permission, and any error (default)
    Status,
    /// Print the settings as JSON
    Show,
    Enable,
    Disable,
    /// Restore default settings (keeps on/off)
    Reset,
    /// Wait for a mouse button press and print which button it was
    Capture {
        /// Seconds to wait (1 to 30)
        #[arg(long, default_value_t = 10)]
        seconds: u64,
    },
    /// Running apps that can get their own profile
    Apps,
    /// Valid system actions, drag gestures, scroll modes, modifiers and button names
    Catalog,
    /// Smooth scrolling options (any subset)
    Scroll(ScrollArgs),
    /// Pointer acceleration and speed
    Pointer {
        #[arg(long)]
        acceleration: Option<bool>,
        /// Tracking speed 0.1 to 10; 1 is the system default
        #[arg(long)]
        speed: Option<f64>,
    },
    /// Button remaps
    Remap {
        #[command(subcommand)]
        action: RemapAction,
    },
    /// Per-app profiles
    App {
        #[command(subcommand)]
        action: AppAction,
    },
}

#[derive(Args, Default)]
pub struct ScrollArgs {
    #[arg(long, value_enum)]
    smoothness: Option<SmoothnessArg>,
    #[arg(long, value_enum)]
    speed: Option<SpeedArg>,
    #[arg(long)]
    reverse: Option<bool>,
    #[arg(long)]
    trackpad_simulation: Option<bool>,
}

#[derive(Subcommand)]
pub enum RemapAction {
    /// Add a remap (replaces one with the same button, modifiers and trigger)
    Add(RemapAdd),
    Remove(RemapKey),
    /// Remaps in effect: the base list, or what applies in one app
    List {
        #[arg(long)]
        app: Option<String>,
    },
}

#[derive(Args)]
pub struct RemapKey {
    /// Button number: 0 left, 1 right, 2 middle, 3 and up extra buttons
    #[arg(long)]
    button: u8,
    /// Keyboard modifier that must be held (repeatable)
    #[arg(long = "mod", value_enum)]
    mods: Vec<ModArg>,
    #[arg(long, value_enum)]
    trigger: TriggerArg,
    /// Bundle id; the remap then only applies in that app
    #[arg(long)]
    app: Option<String>,
}

#[derive(Args)]
pub struct RemapAdd {
    #[command(flatten)]
    key: RemapKey,
    #[command(flatten)]
    action: ActionArgs,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
pub struct ActionArgs {
    /// System action id, see `openwindow mouse catalog`
    #[arg(long)]
    system: Option<String>,
    /// Keyboard shortcut, e.g. cmd+shift+4
    #[arg(long)]
    key: Option<String>,
    /// Act as another mouse button
    #[arg(long)]
    button_to: Option<u8>,
    /// Swallow the button
    #[arg(long)]
    disable: bool,
    /// Drag gesture id (needs --trigger drag)
    #[arg(long)]
    drag: Option<String>,
    /// Scroll mode while held (needs --trigger hold)
    #[arg(long, value_enum)]
    scroll_mode: Option<ScrollModeArg>,
}

#[derive(Subcommand)]
pub enum AppAction {
    /// Create a profile
    Add {
        bundle_id: String,
        #[arg(long)]
        name: Option<String>,
        /// Leave the mouse alone in this app
        #[arg(long)]
        disable: bool,
    },
    Remove {
        bundle_id: String,
    },
    /// Override scroll settings in this app (creates the profile if needed)
    Scroll {
        bundle_id: String,
        #[command(flatten)]
        scroll: ScrollArgs,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum SmoothnessArg {
    Off,
    Regular,
    High,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum SpeedArg {
    Low,
    Medium,
    High,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ModArg {
    Shift,
    Control,
    Alt,
    Command,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum TriggerArg {
    Click,
    Double,
    Triple,
    Hold,
    Drag,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ScrollModeArg {
    Horizontal,
    Zoom,
    Quick,
    Precise,
}

impl From<SmoothnessArg> for Smoothness {
    fn from(a: SmoothnessArg) -> Self {
        match a {
            SmoothnessArg::Off => Self::Off,
            SmoothnessArg::Regular => Self::Regular,
            SmoothnessArg::High => Self::High,
        }
    }
}

impl From<SpeedArg> for ScrollSpeed {
    fn from(a: SpeedArg) -> Self {
        match a {
            SpeedArg::Low => Self::Low,
            SpeedArg::Medium => Self::Medium,
            SpeedArg::High => Self::High,
        }
    }
}

impl From<ModArg> for ModKey {
    fn from(a: ModArg) -> Self {
        match a {
            ModArg::Shift => Self::Shift,
            ModArg::Control => Self::Control,
            ModArg::Alt => Self::Alt,
            ModArg::Command => Self::Command,
        }
    }
}

impl From<TriggerArg> for Trigger {
    fn from(a: TriggerArg) -> Self {
        match a {
            TriggerArg::Click => Self::Click { count: 1 },
            TriggerArg::Double => Self::Click { count: 2 },
            TriggerArg::Triple => Self::Click { count: 3 },
            TriggerArg::Hold => Self::Hold,
            TriggerArg::Drag => Self::Drag,
        }
    }
}

impl From<ScrollModeArg> for ScrollMode {
    fn from(a: ScrollModeArg) -> Self {
        match a {
            ScrollModeArg::Horizontal => Self::Horizontal,
            ScrollModeArg::Zoom => Self::Zoom,
            ScrollModeArg::Quick => Self::Quick,
            ScrollModeArg::Precise => Self::Precise,
        }
    }
}

pub fn run(action: MouseAction, call: Call) -> Result<Value, String> {
    match action {
        MouseAction::Status => call("mouse.status", Value::Null),
        MouseAction::Show => call("mouse.get", Value::Null),
        MouseAction::Enable => call("mouse.enable", json!({ "enabled": true })),
        MouseAction::Disable => call("mouse.enable", json!({ "enabled": false })),
        MouseAction::Reset => call("mouse.reset", Value::Null),
        MouseAction::Capture { seconds } => capture(seconds, call),
        MouseAction::Apps => call("mouse.apps", Value::Null),
        MouseAction::Catalog => call("mouse.catalog", Value::Null),
        MouseAction::Scroll(args) => edit(call, |s| {
            apply_scroll(&mut s.scroll, &args);
            Ok(())
        }),
        MouseAction::Pointer {
            acceleration,
            speed,
        } => edit(call, |s| {
            s.pointer.acceleration = acceleration.unwrap_or(s.pointer.acceleration);
            s.pointer.speed = speed.unwrap_or(s.pointer.speed);
            Ok(())
        }),
        MouseAction::Remap { action } => remap(action, call),
        MouseAction::App { action } => app(action, call),
    }
}

fn capture(seconds: u64, call: Call) -> Result<Value, String> {
    eprintln!("press a mouse button (waiting up to {seconds} s)...");
    let timeout_ms = seconds.saturating_mul(1000);
    call("mouse.capture_button", json!({ "timeout_ms": timeout_ms }))
}

/// get -> modify -> set.
fn edit(
    call: Call,
    change: impl FnOnce(&mut Settings) -> Result<(), String>,
) -> Result<Value, String> {
    let mut settings = fetch(call)?;
    change(&mut settings)?;
    let params = serde_json::to_value(&settings).map_err(|e| e.to_string())?;
    call("mouse.set", params)
}

fn fetch(call: Call) -> Result<Settings, String> {
    from_json(call("mouse.get", Value::Null)?)
}

fn from_json<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn apply_scroll(scroll: &mut ScrollSettings, args: &ScrollArgs) {
    let patch = scroll_patch(args);
    *scroll = patch.apply(scroll);
}

fn scroll_patch(args: &ScrollArgs) -> ScrollPatch {
    ScrollPatch {
        smoothness: args.smoothness.map(Into::into),
        trackpad_simulation: args.trackpad_simulation,
        speed: args.speed.map(Into::into),
        reverse_direction: args.reverse,
        ..ScrollPatch::default()
    }
}

// ------------------------------------------------------------------- remaps

fn remap(action: RemapAction, call: Call) -> Result<Value, String> {
    match action {
        RemapAction::Add(add) => edit(call, |s| {
            add_remap(s, build_remap(&add)?, add.key.app.as_deref())
        }),
        RemapAction::Remove(key) => edit(call, |s| remove_remap(s, &key)),
        RemapAction::List { app } => {
            let settings = fetch(call)?;
            list_remaps(&settings, app.as_deref())
        }
    }
}

fn parse_id<T: DeserializeOwned>(what: &str, id: &str) -> Result<T, String> {
    serde_json::from_value(json!(id)).map_err(|_| {
        format!("unknown {what} `{id}` (see `openwindow mouse catalog` for valid ids)")
    })
}

fn build_action(args: &ActionArgs) -> Result<Action, String> {
    if let Some(id) = &args.system {
        return Ok(Action::System {
            action: parse_id::<SystemAction>("system action", id)?,
        });
    }
    if let Some(shortcut) = &args.key {
        return Ok(Action::Key {
            shortcut: shortcut.clone(),
        });
    }
    if let Some(button) = args.button_to {
        return Ok(Action::Button { button });
    }
    if let Some(id) = &args.drag {
        return Ok(Action::Drag {
            gesture: parse_id::<DragGesture>("drag gesture", id)?,
        });
    }
    if let Some(mode) = args.scroll_mode {
        return Ok(Action::ScrollMode { mode: mode.into() });
    }
    Ok(Action::Disabled)
}

fn key_of(key: &RemapKey) -> (u8, Vec<ModKey>, Trigger) {
    let mods = key.mods.iter().map(|&m| m.into()).collect();
    (key.button, mods, key.trigger.into())
}

fn build_remap(add: &RemapAdd) -> Result<Remap, String> {
    let (button, modifiers, trigger) = key_of(&add.key);
    Ok(Remap {
        button,
        modifiers,
        trigger,
        action: build_action(&add.action)?,
    })
}

fn profile_mut<'a>(settings: &'a mut Settings, bundle_id: &str) -> &'a mut AppProfile {
    let index = settings
        .apps
        .iter()
        .position(|a| a.bundle_id == bundle_id)
        .unwrap_or_else(|| {
            settings.apps.push(AppProfile {
                bundle_id: bundle_id.to_string(),
                ..AppProfile::default()
            });
            settings.apps.len() - 1
        });
    &mut settings.apps[index]
}

fn existing_profile<'a>(
    settings: &'a mut Settings,
    bundle_id: &str,
) -> Result<&'a mut AppProfile, String> {
    settings
        .apps
        .iter_mut()
        .find(|a| a.bundle_id == bundle_id)
        .ok_or_else(|| format!("no profile for {bundle_id}"))
}

fn add_remap(settings: &mut Settings, remap: Remap, app: Option<&str>) -> Result<(), String> {
    let key = remap.key();
    let list = match app {
        None => &mut settings.buttons,
        Some(id) => {
            let profile = profile_mut(settings, id);
            profile.removed_buttons.retain(|r| r.key() != key);
            &mut profile.buttons
        }
    };
    list.retain(|r| r.key() != key);
    list.push(remap);
    Ok(())
}

fn remove_remap(settings: &mut Settings, key: &RemapKey) -> Result<(), String> {
    let wanted = {
        let (button, mut mods, trigger) = key_of(key);
        mods.sort();
        mods.dedup();
        (button, mods, trigger)
    };
    let missing = || "no such remap".to_string();
    let Some(id) = key.app.as_deref() else {
        let before = settings.buttons.len();
        settings.buttons.retain(|r| r.key() != wanted);
        return (settings.buttons.len() < before)
            .then_some(())
            .ok_or_else(missing);
    };
    let base = settings.buttons.iter().find(|r| r.key() == wanted).cloned();
    let profile = existing_profile(settings, id)?;
    let before = profile.buttons.len();
    profile.buttons.retain(|r| r.key() != wanted);
    if profile.buttons.len() < before {
        return Ok(());
    }
    // Not an app override: hide the base remap in this app instead.
    let base = base.ok_or_else(missing)?;
    if !profile.removed_buttons.iter().any(|r| r.key() == wanted) {
        profile.removed_buttons.push(base);
    }
    Ok(())
}

fn list_remaps(settings: &Settings, app: Option<&str>) -> Result<Value, String> {
    if let Some(id) = app {
        if !settings.apps.iter().any(|a| a.bundle_id == id) {
            return Err(format!("no profile for {id}"));
        }
    }
    let buttons = settings.effective(app).buttons;
    serde_json::to_value(buttons).map_err(|e| e.to_string())
}

// --------------------------------------------------------------------- apps

fn app(action: AppAction, call: Call) -> Result<Value, String> {
    match action {
        AppAction::Add {
            bundle_id,
            name,
            disable,
        } => edit(call, |s| add_app(s, bundle_id, name, disable)),
        AppAction::Remove { bundle_id } => edit(call, |s| {
            let before = s.apps.len();
            s.apps.retain(|a| a.bundle_id != bundle_id);
            (s.apps.len() < before)
                .then_some(())
                .ok_or_else(|| format!("no profile for {bundle_id}"))
        }),
        AppAction::Scroll { bundle_id, scroll } => edit(call, |s| {
            let profile = profile_mut(s, &bundle_id);
            let patch = scroll_patch(&scroll);
            profile.scroll.smoothness = patch.smoothness.or(profile.scroll.smoothness);
            profile.scroll.speed = patch.speed.or(profile.scroll.speed);
            profile.scroll.reverse_direction =
                patch.reverse_direction.or(profile.scroll.reverse_direction);
            profile.scroll.trackpad_simulation = patch
                .trackpad_simulation
                .or(profile.scroll.trackpad_simulation);
            Ok(())
        }),
    }
}

fn add_app(
    settings: &mut Settings,
    bundle_id: String,
    name: Option<String>,
    disabled: bool,
) -> Result<(), String> {
    if settings.apps.iter().any(|a| a.bundle_id == bundle_id) {
        return Err(format!("{bundle_id} already has a profile"));
    }
    settings.apps.push(AppProfile {
        name: name.unwrap_or_default(),
        bundle_id,
        disabled,
        ..AppProfile::default()
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use std::cell::RefCell;

    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        action: MouseAction,
    }

    /// A daemon double holding settings; records every method called.
    struct Fake {
        settings: RefCell<Settings>,
        calls: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                settings: RefCell::new(Settings::default()),
                calls: RefCell::default(),
            }
        }
        fn call(&self, method: &str, params: Value) -> Result<Value, String> {
            self.calls.borrow_mut().push(method.to_string());
            match method {
                "mouse.get" => Ok(serde_json::to_value(&*self.settings.borrow()).unwrap()),
                "mouse.set" => {
                    let s: Settings = serde_json::from_value(params).map_err(|e| e.to_string())?;
                    s.validate()?;
                    *self.settings.borrow_mut() = s;
                    Ok(json!({ "ok": true }))
                }
                other => Ok(json!({ "method": other, "params": params })),
            }
        }
        fn run(&self, args: &[&str]) -> Result<Value, String> {
            let mut argv = vec!["mouse"];
            argv.extend_from_slice(args);
            let action = Cli::try_parse_from(argv).map_err(|e| e.to_string())?.action;
            run(action, &|m, p| self.call(m, p))
        }
        fn settings(&self) -> Settings {
            self.settings.borrow().clone()
        }
    }

    #[test]
    fn simple_commands_map_to_methods() {
        let fake = Fake::new();
        assert_eq!(fake.run(&["status"]).unwrap()["method"], "mouse.status");
        assert_eq!(
            fake.run(&["enable"]).unwrap()["params"],
            json!({ "enabled": true })
        );
        assert_eq!(
            fake.run(&["disable"]).unwrap()["params"],
            json!({ "enabled": false })
        );
        assert_eq!(
            fake.run(&["capture", "--seconds", "3"]).unwrap()["params"],
            json!({ "timeout_ms": 3000 })
        );
        for (arg, method) in [
            ("show", "mouse.get"),
            ("reset", "mouse.reset"),
            ("apps", "mouse.apps"),
            ("catalog", "mouse.catalog"),
        ] {
            assert!(fake.calls.borrow().iter().all(|c| c != method));
            let _ = fake.run(&[arg]);
            assert_eq!(fake.calls.borrow().last().unwrap(), method);
        }
    }

    #[test]
    fn scroll_flags_change_only_what_is_given() {
        let fake = Fake::new();
        fake.run(&["scroll", "--smoothness", "high", "--reverse", "true"])
            .unwrap();
        let s = fake.settings().scroll;
        assert_eq!(s.smoothness, Smoothness::High);
        assert!(s.reverse_direction);
        assert_eq!(s.speed, ScrollSpeed::Medium);
        assert!(s.trackpad_simulation);
        fake.run(&["scroll", "--trackpad-simulation", "false", "--speed", "low"])
            .unwrap();
        let s = fake.settings().scroll;
        assert!(!s.trackpad_simulation && s.reverse_direction);
        assert_eq!(s.speed, ScrollSpeed::Low);
    }

    #[test]
    fn pointer_flags() {
        let fake = Fake::new();
        fake.run(&["pointer", "--acceleration", "false", "--speed", "2.5"])
            .unwrap();
        let p = fake.settings().pointer;
        assert!(!p.acceleration);
        assert_eq!(p.speed, 2.5);
        assert!(fake.run(&["pointer", "--speed", "50"]).is_err());
    }

    #[test]
    fn remap_add_builds_each_action_and_replaces_same_key() {
        let fake = Fake::new();
        fake.run(&[
            "remap",
            "add",
            "--button",
            "5",
            "--mod",
            "shift",
            "--mod",
            "alt",
            "--trigger",
            "double",
            "--system",
            "mission_control",
        ])
        .unwrap();
        let added = fake.settings().buttons.last().cloned().unwrap();
        assert_eq!(added.button, 5);
        assert_eq!(added.modifiers, [ModKey::Shift, ModKey::Alt]);
        assert_eq!(added.trigger, Trigger::Click { count: 2 });
        assert_eq!(
            added.action,
            Action::System {
                action: SystemAction::MissionControl
            }
        );

        fake.run(&[
            "remap",
            "add",
            "--button",
            "5",
            "--mod",
            "alt",
            "--mod",
            "shift",
            "--trigger",
            "double",
            "--key",
            "cmd+w",
        ])
        .unwrap();
        let buttons = fake.settings().buttons;
        assert_eq!(buttons.len(), 4);
        assert_eq!(
            buttons.last().unwrap().action,
            Action::Key {
                shortcut: "cmd+w".into()
            }
        );

        fake.run(&[
            "remap",
            "add",
            "--button",
            "6",
            "--trigger",
            "hold",
            "--scroll-mode",
            "precise",
        ])
        .unwrap();
        fake.run(&[
            "remap",
            "add",
            "--button",
            "7",
            "--trigger",
            "drag",
            "--drag",
            "scroll_and_navigate",
        ])
        .unwrap();
        fake.run(&[
            "remap",
            "add",
            "--button",
            "8",
            "--trigger",
            "click",
            "--button-to",
            "2",
        ])
        .unwrap();
        fake.run(&[
            "remap",
            "add",
            "--button",
            "9",
            "--trigger",
            "triple",
            "--disable",
        ])
        .unwrap();
        let actions: Vec<_> = fake
            .settings()
            .buttons
            .iter()
            .skip(4)
            .map(|r| r.action.clone())
            .collect();
        assert_eq!(
            actions,
            [
                Action::ScrollMode {
                    mode: ScrollMode::Precise
                },
                Action::Drag {
                    gesture: DragGesture::ScrollAndNavigate
                },
                Action::Button { button: 2 },
                Action::Disabled,
            ]
        );
    }

    #[test]
    fn remap_add_needs_exactly_one_action_and_known_ids() {
        let fake = Fake::new();
        assert!(fake
            .run(&["remap", "add", "--button", "5", "--trigger", "click"])
            .is_err());
        assert!(fake
            .run(&[
                "remap",
                "add",
                "--button",
                "5",
                "--trigger",
                "click",
                "--disable",
                "--key",
                "a"
            ])
            .is_err());
        let err = fake
            .run(&[
                "remap",
                "add",
                "--button",
                "5",
                "--trigger",
                "click",
                "--system",
                "warp",
            ])
            .unwrap_err();
        assert!(err.contains("catalog"));
        let err = fake
            .run(&[
                "remap",
                "add",
                "--button",
                "5",
                "--trigger",
                "click",
                "--drag",
                "warp",
            ])
            .unwrap_err();
        assert!(err.contains("catalog"));
        // The daemon's validation (drag action needs a drag trigger) surfaces unchanged.
        let err = fake
            .run(&[
                "remap",
                "add",
                "--button",
                "5",
                "--trigger",
                "click",
                "--drag",
                "scroll_and_navigate",
            ])
            .unwrap_err();
        assert!(err.contains("drag"));
    }

    #[test]
    fn remap_remove_base_and_missing() {
        let fake = Fake::new();
        fake.run(&["remap", "remove", "--button", "3", "--trigger", "click"])
            .unwrap();
        assert_eq!(fake.settings().buttons.len(), 2);
        assert!(fake
            .run(&["remap", "remove", "--button", "3", "--trigger", "click"])
            .is_err());
    }

    #[test]
    fn app_remaps_override_and_remove_base_remaps() {
        let fake = Fake::new();
        fake.run(&[
            "remap",
            "add",
            "--button",
            "3",
            "--trigger",
            "click",
            "--key",
            "cmd+w",
            "--app",
            "com.x.app",
        ])
        .unwrap();
        let s = fake.settings();
        assert_eq!(s.apps.len(), 1);
        assert_eq!(s.apps[0].buttons.len(), 1);
        assert_eq!(s.buttons.len(), 3);

        // Removing a base remap in the app hides it there only.
        fake.run(&[
            "remap",
            "remove",
            "--button",
            "4",
            "--trigger",
            "click",
            "--app",
            "com.x.app",
        ])
        .unwrap();
        let s = fake.settings();
        assert_eq!(s.buttons.len(), 3);
        assert_eq!(s.apps[0].removed_buttons.len(), 1);
        let listed = fake.run(&["remap", "list", "--app", "com.x.app"]).unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 2);

        // Removing the override goes away; re-adding the hidden remap un-hides it.
        fake.run(&[
            "remap",
            "remove",
            "--button",
            "3",
            "--trigger",
            "click",
            "--app",
            "com.x.app",
        ])
        .unwrap();
        assert!(fake.settings().apps[0].buttons.is_empty());
        fake.run(&[
            "remap",
            "add",
            "--button",
            "4",
            "--trigger",
            "click",
            "--system",
            "forward",
            "--app",
            "com.x.app",
        ])
        .unwrap();
        assert!(fake.settings().apps[0].removed_buttons.is_empty());

        assert!(fake
            .run(&[
                "remap",
                "remove",
                "--button",
                "3",
                "--trigger",
                "click",
                "--app",
                "com.none"
            ])
            .is_err());
        assert!(fake.run(&["remap", "list", "--app", "com.none"]).is_err());
        assert_eq!(
            fake.run(&["remap", "list"])
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn app_add_remove_and_scroll() {
        let fake = Fake::new();
        fake.run(&["app", "add", "com.x.app", "--name", "X", "--disable"])
            .unwrap();
        let s = fake.settings();
        assert_eq!((s.apps[0].name.as_str(), s.apps[0].disabled), ("X", true));
        assert!(fake.run(&["app", "add", "com.x.app"]).is_err());

        fake.run(&[
            "app",
            "scroll",
            "com.x.app",
            "--smoothness",
            "off",
            "--reverse",
            "true",
        ])
        .unwrap();
        fake.run(&["app", "scroll", "com.y.app", "--speed", "high"])
            .unwrap();
        let s = fake.settings();
        assert_eq!(s.apps[0].scroll.smoothness, Some(Smoothness::Off));
        assert_eq!(s.apps[0].scroll.reverse_direction, Some(true));
        assert_eq!(s.apps[1].scroll.speed, Some(ScrollSpeed::High));
        assert_eq!(s.apps[1].scroll.smoothness, None);

        fake.run(&["app", "remove", "com.x.app"]).unwrap();
        assert_eq!(fake.settings().apps.len(), 1);
        assert!(fake.run(&["app", "remove", "com.x.app"]).is_err());
    }
}
