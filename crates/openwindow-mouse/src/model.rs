//! Settings model of the mouse module: what the user configures and what the wire protocol
//! carries. Pure data plus validation and per-app resolution; no OS access.

use openwindow_platform::Chord;
use serde::{Deserialize, Serialize};

/// Keyboard modifier that can be held while using the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModKey {
    Shift,
    Control,
    /// Option.
    Alt,
    /// Command.
    Command,
}

/// Mouse button number as macOS counts them: 0 left, 1 right, 2 middle, 3 and up are the
/// extra buttons (button 4 on the box is number 3).
pub type Button = u8;

pub const MAX_BUTTON: Button = 31;

// ---------------------------------------------------------------- scrolling

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Smoothness {
    /// Wheel ticks are passed through unchanged (reverse direction and modifiers still apply).
    Off,
    Regular,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollSpeed {
    Low,
    Medium,
    High,
}

/// What a held keyboard modifier (or mouse button, see [`Action::ScrollMode`]) does to scrolling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollMode {
    /// Vertical wheel movement scrolls sideways.
    Horizontal,
    /// Wheel movement zooms (Cmd-scroll style magnify).
    Zoom,
    /// Scroll much further per tick.
    Quick,
    /// Scroll much less per tick.
    Precise,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScrollSettings {
    pub smoothness: Smoothness,
    /// Emulate a trackpad: gesture phases and momentum after the wheel stops.
    pub trackpad_simulation: bool,
    pub speed: ScrollSpeed,
    /// Scroll the opposite way.
    pub reverse_direction: bool,
    /// Keyboard modifier for each [`ScrollMode`]; `None` disables that mode.
    pub horizontal_modifier: Option<ModKey>,
    pub zoom_modifier: Option<ModKey>,
    pub quick_modifier: Option<ModKey>,
    pub precise_modifier: Option<ModKey>,
}

impl Default for ScrollSettings {
    fn default() -> Self {
        Self {
            smoothness: Smoothness::Regular,
            trackpad_simulation: true,
            speed: ScrollSpeed::Medium,
            reverse_direction: false,
            horizontal_modifier: Some(ModKey::Shift),
            zoom_modifier: Some(ModKey::Command),
            quick_modifier: Some(ModKey::Alt),
            precise_modifier: Some(ModKey::Control),
        }
    }
}

impl ScrollSettings {
    /// The mode a set of held modifiers selects, first match in the order
    /// horizontal, zoom, quick, precise.
    pub fn mode_for(&self, held: &[ModKey]) -> Option<ScrollMode> {
        let hit = |m: Option<ModKey>| m.is_some_and(|m| held.contains(&m));
        if hit(self.horizontal_modifier) {
            Some(ScrollMode::Horizontal)
        } else if hit(self.zoom_modifier) {
            Some(ScrollMode::Zoom)
        } else if hit(self.quick_modifier) {
            Some(ScrollMode::Quick)
        } else if hit(self.precise_modifier) {
            Some(ScrollMode::Precise)
        } else {
            None
        }
    }
}

/// Per-app changes to [`ScrollSettings`]; only the fields that are set override the base.
/// For the four modifier fields `Some(None)` means "disabled in this app".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScrollPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smoothness: Option<Smoothness>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trackpad_simulation: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<ScrollSpeed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reverse_direction: Option<bool>,
    #[serde(with = "double_option", skip_serializing_if = "Option::is_none")]
    pub horizontal_modifier: Option<Option<ModKey>>,
    #[serde(with = "double_option", skip_serializing_if = "Option::is_none")]
    pub zoom_modifier: Option<Option<ModKey>>,
    #[serde(with = "double_option", skip_serializing_if = "Option::is_none")]
    pub quick_modifier: Option<Option<ModKey>>,
    #[serde(with = "double_option", skip_serializing_if = "Option::is_none")]
    pub precise_modifier: Option<Option<ModKey>>,
}

impl ScrollPatch {
    pub fn apply(&self, base: &ScrollSettings) -> ScrollSettings {
        ScrollSettings {
            smoothness: self.smoothness.unwrap_or(base.smoothness),
            trackpad_simulation: self.trackpad_simulation.unwrap_or(base.trackpad_simulation),
            speed: self.speed.unwrap_or(base.speed),
            reverse_direction: self.reverse_direction.unwrap_or(base.reverse_direction),
            horizontal_modifier: self.horizontal_modifier.unwrap_or(base.horizontal_modifier),
            zoom_modifier: self.zoom_modifier.unwrap_or(base.zoom_modifier),
            quick_modifier: self.quick_modifier.unwrap_or(base.quick_modifier),
            precise_modifier: self.precise_modifier.unwrap_or(base.precise_modifier),
        }
    }
}

/// JSON: absent = no override, `null` = override to "none", a value = override.
mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(
        value: &Option<Option<T>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            None => s.serialize_none(),
            Some(inner) => inner.serialize(s),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

// ------------------------------------------------------------------ pointer

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PointerSettings {
    /// `false` turns macOS mouse acceleration off (constant pointer speed per mouse movement).
    pub acceleration: bool,
    /// Tracking speed, 0.1 ..= 10.0; 1.0 is the system default. Applied system-wide to mice.
    pub speed: f64,
}

impl Default for PointerSettings {
    fn default() -> Self {
        Self {
            acceleration: true,
            speed: 1.0,
        }
    }
}

// ------------------------------------------------------------------ buttons

/// What a mouse button does when it is dragged while held down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DragGesture {
    /// Dragging emulates a two-finger trackpad swipe: scroll in any direction, swipe between
    /// pages, delete mails, snap windows with Swish.
    ScrollAndNavigate,
    /// Dragging emulates a three-finger swipe: left/right switches Spaces, up opens Mission
    /// Control, down opens App Exposé.
    SpacesAndMissionControl,
    /// Dragging emulates a pinch: spread shows the Desktop, pinch opens Launchpad.
    DesktopAndLaunchpad,
}

/// One-shot system actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemAction {
    MissionControl,
    AppExpose,
    ShowDesktop,
    Launchpad,
    SpaceLeft,
    SpaceRight,
    /// Look up the word under the pointer / Quick Look (three-finger tap on a trackpad).
    LookUp,
    /// Smart zoom (two-finger double tap on a trackpad).
    SmartZoom,
    /// Page back (Cmd+[).
    Back,
    /// Page forward (Cmd+]).
    Forward,
    ZoomIn,
    ZoomOut,
    NotificationCenter,
    ControlCenter,
    Spotlight,
    Siri,
    Dictation,
    EmojiPicker,
    /// Screenshot of a selected area (Cmd+Shift+4).
    Screenshot,
    LockScreen,
    PlayPause,
    NextTrack,
    PreviousTrack,
    VolumeUp,
    VolumeDown,
    Mute,
    BrightnessUp,
    BrightnessDown,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// The button does nothing (the click is swallowed).
    Disabled,
    /// Act as another mouse button (0 left, 1 right, 2 middle, 3+ extra).
    Button {
        button: Button,
    },
    /// Press a keyboard shortcut written as a chord, e.g. `cmd+shift+4`; see
    /// `openwindow_platform::Chord`.
    Key {
        shortcut: String,
    },
    System {
        action: SystemAction,
    },
    /// Only valid with [`Trigger::Drag`].
    Drag {
        gesture: DragGesture,
    },
    /// Only valid with [`Trigger::Hold`]: while the button is held, scrolling uses this mode.
    ScrollMode {
        mode: ScrollMode,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    /// `count` presses in quick succession (1 click, 2 double click, 3 triple click); fires on
    /// the last press's release.
    Click { count: u8 },
    /// Fires once the button has been held for the hold threshold without dragging.
    Hold,
    /// Fires when the pointer moves past the drag threshold while the button is held.
    Drag,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remap {
    pub button: Button,
    /// Keyboard modifiers that must be held when the button goes down (exact match).
    #[serde(default)]
    pub modifiers: Vec<ModKey>,
    pub trigger: Trigger,
    pub action: Action,
}

impl Remap {
    /// Remaps with the same key replace each other (per-app overrides, `mouse.set` dedupe).
    pub fn key(&self) -> (Button, Vec<ModKey>, Trigger) {
        let mut mods = self.modifiers.clone();
        mods.sort();
        mods.dedup();
        (self.button, mods, self.trigger)
    }
}

// ----------------------------------------------------------------- per app

/// Settings for one application, identified by bundle id (`com.apple.Safari`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppProfile {
    pub bundle_id: String,
    /// Human name, for display only.
    pub name: String,
    /// Leave the mouse entirely alone while this app is in front.
    pub disabled: bool,
    pub scroll: ScrollPatch,
    /// Replace base remaps with the same key and add new ones.
    pub buttons: Vec<Remap>,
    /// Base remaps (by key) that do not apply in this app.
    pub removed_buttons: Vec<Remap>,
}

// ----------------------------------------------------------------- settings

pub const MAX_APPS: usize = 200;
pub const MAX_REMAPS: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub scroll: ScrollSettings,
    pub pointer: PointerSettings,
    pub buttons: Vec<Remap>,
    pub apps: Vec<AppProfile>,
}

impl Default for Settings {
    /// Off until the user turns it on (it needs Accessibility and changes input globally), with
    /// the remaps a three-button-plus mouse usually wants.
    fn default() -> Self {
        Self {
            enabled: false,
            scroll: ScrollSettings::default(),
            pointer: PointerSettings::default(),
            buttons: default_buttons(),
            apps: Vec::new(),
        }
    }
}

/// Middle button drag = Spaces & Mission Control, button 4 = Back, button 5 = Forward.
pub fn default_buttons() -> Vec<Remap> {
    let on = |button, trigger, action| Remap {
        button,
        modifiers: Vec::new(),
        trigger,
        action,
    };
    vec![
        on(
            2,
            Trigger::Drag,
            Action::Drag {
                gesture: DragGesture::SpacesAndMissionControl,
            },
        ),
        on(
            3,
            Trigger::Click { count: 1 },
            Action::System {
                action: SystemAction::Back,
            },
        ),
        on(
            4,
            Trigger::Click { count: 1 },
            Action::System {
                action: SystemAction::Forward,
            },
        ),
    ]
}

/// What applies while one app is in front.
#[derive(Debug, Clone, PartialEq)]
pub struct Effective {
    pub enabled: bool,
    pub scroll: ScrollSettings,
    pub buttons: Vec<Remap>,
}

impl Settings {
    /// Base settings with the profile of `bundle_id` (if any) applied.
    pub fn effective(&self, bundle_id: Option<&str>) -> Effective {
        let profile = bundle_id.and_then(|id| self.apps.iter().find(|a| a.bundle_id == id));
        let Some(profile) = profile else {
            return Effective {
                enabled: self.enabled,
                scroll: self.scroll.clone(),
                buttons: self.buttons.clone(),
            };
        };
        let removed: Vec<_> = profile.removed_buttons.iter().map(Remap::key).collect();
        let overridden: Vec<_> = profile.buttons.iter().map(Remap::key).collect();
        let mut buttons: Vec<Remap> = self
            .buttons
            .iter()
            .filter(|r| {
                let k = r.key();
                !removed.contains(&k) && !overridden.contains(&k)
            })
            .cloned()
            .collect();
        buttons.extend(profile.buttons.iter().cloned());
        Effective {
            enabled: self.enabled && !profile.disabled,
            scroll: profile.scroll.apply(&self.scroll),
            buttons,
        }
    }

    /// Checks everything the wire accepts. The message starts with the offending field path.
    pub fn validate(&self) -> Result<(), String> {
        let speed = self.pointer.speed;
        if !(0.1..=10.0).contains(&speed) {
            return Err("pointer.speed must be from 0.1 to 10.0".into());
        }
        validate_remaps("buttons", &self.buttons)?;
        if self.apps.len() > MAX_APPS {
            return Err(format!("apps: at most {MAX_APPS} profiles"));
        }
        for (i, app) in self.apps.iter().enumerate() {
            if app.bundle_id.trim().is_empty() {
                return Err(format!("apps[{i}].bundle_id must not be empty"));
            }
            if self.apps[..i].iter().any(|a| a.bundle_id == app.bundle_id) {
                return Err(format!(
                    "apps[{i}].bundle_id `{}` is listed twice",
                    app.bundle_id
                ));
            }
            validate_remaps(&format!("apps[{i}].buttons"), &app.buttons)?;
            validate_remaps(&format!("apps[{i}].removed_buttons"), &app.removed_buttons)?;
        }
        Ok(())
    }
}

fn validate_remaps(path: &str, remaps: &[Remap]) -> Result<(), String> {
    if remaps.len() > MAX_REMAPS {
        return Err(format!("{path}: at most {MAX_REMAPS} remaps"));
    }
    for (i, r) in remaps.iter().enumerate() {
        let at = format!("{path}[{i}]");
        if r.button > MAX_BUTTON {
            return Err(format!("{at}.button must be 0 to {MAX_BUTTON}"));
        }
        if let Trigger::Click { count } = r.trigger {
            if !(1..=3).contains(&count) {
                return Err(format!("{at}.trigger.count must be 1, 2 or 3"));
            }
        }
        if remaps[..i].iter().any(|o| o.key() == r.key()) {
            return Err(format!(
                "{at}: button, modifiers and trigger are already used"
            ));
        }
        match (&r.action, r.trigger) {
            (Action::Drag { .. }, Trigger::Drag) => {}
            (Action::Drag { .. }, _) => {
                return Err(format!("{at}: drag actions need a drag trigger"))
            }
            (_, Trigger::Drag) => return Err(format!("{at}: a drag trigger needs a drag action")),
            (Action::ScrollMode { .. }, Trigger::Hold) => {}
            (Action::ScrollMode { .. }, _) => {
                return Err(format!("{at}: scroll mode actions need a hold trigger"))
            }
            (Action::Button { button }, _) if *button > MAX_BUTTON => {
                return Err(format!("{at}.action.button must be 0 to {MAX_BUTTON}"))
            }
            (Action::Key { shortcut }, _) => {
                Chord::parse(shortcut).map_err(|e| format!("{at}.action.shortcut: {e}"))?;
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_round_trip() {
        let settings = Settings::default();
        settings.validate().unwrap();
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
    }

    #[test]
    fn partial_json_fills_defaults() {
        let s: Settings = serde_json::from_str(r#"{"scroll":{"reverse_direction":true}}"#).unwrap();
        assert!(s.scroll.reverse_direction);
        assert_eq!(s.scroll.smoothness, Smoothness::Regular);
        assert_eq!(s.buttons, default_buttons());
    }

    #[test]
    fn scroll_patch_distinguishes_absent_from_null() {
        let patch: ScrollPatch =
            serde_json::from_str(r#"{"horizontal_modifier":null,"speed":"high"}"#).unwrap();
        let out = patch.apply(&ScrollSettings::default());
        assert_eq!(out.horizontal_modifier, None);
        assert_eq!(out.zoom_modifier, Some(ModKey::Command));
        assert_eq!(out.speed, ScrollSpeed::High);
    }

    #[test]
    fn scroll_patch_round_trips_inherit_and_none() {
        let patch = ScrollPatch {
            zoom_modifier: Some(None),
            ..ScrollPatch::default()
        };
        let json = serde_json::to_string(&patch).unwrap();
        assert_eq!(json, r#"{"zoom_modifier":null}"#);
        assert_eq!(serde_json::from_str::<ScrollPatch>(&json).unwrap(), patch);
        let empty = serde_json::to_string(&ScrollPatch::default()).unwrap();
        assert_eq!(empty, "{}");
    }

    #[test]
    fn app_profile_overrides_removes_and_disables() {
        let mut s = Settings {
            enabled: true,
            ..Settings::default()
        };
        let forward = s.buttons[2].clone();
        let key = Remap {
            button: 3,
            modifiers: vec![],
            trigger: Trigger::Click { count: 1 },
            action: Action::Key {
                shortcut: "cmd+w".into(),
            },
        };
        s.apps.push(AppProfile {
            bundle_id: "com.example.app".into(),
            buttons: vec![key.clone()],
            removed_buttons: vec![forward.clone()],
            ..AppProfile::default()
        });
        let eff = s.effective(Some("com.example.app"));
        assert!(eff.buttons.contains(&key));
        assert!(!eff.buttons.contains(&forward));
        assert_eq!(eff.buttons.len(), 2);
        assert_eq!(s.effective(Some("other")).buttons, s.buttons);

        s.apps[0].disabled = true;
        assert!(!s.effective(Some("com.example.app")).enabled);
    }

    #[test]
    fn mode_for_picks_first_matching_modifier() {
        let s = ScrollSettings::default();
        assert_eq!(s.mode_for(&[ModKey::Shift]), Some(ScrollMode::Horizontal));
        assert_eq!(s.mode_for(&[ModKey::Alt]), Some(ScrollMode::Quick));
        assert_eq!(s.mode_for(&[]), None);
    }

    #[test]
    fn validate_rejects_bad_input() {
        let bad = |f: &dyn Fn(&mut Settings)| {
            let mut s = Settings::default();
            f(&mut s);
            s.validate().unwrap_err()
        };
        assert!(bad(&|s| s.pointer.speed = 0.0).starts_with("pointer.speed"));
        assert!(bad(&|s| s.buttons[0].button = 40).starts_with("buttons[0].button"));
        assert!(bad(&|s| s.buttons[1] = s.buttons[2].clone()).contains("already used"));
        assert!(bad(&|s| s.buttons[0].trigger = Trigger::Hold).contains("drag"));
        assert!(bad(&|s| {
            s.buttons[1].action = Action::Key {
                shortcut: "cmd+".into(),
            }
        })
        .contains("shortcut"));
        assert!(bad(&|s| s.apps.push(AppProfile::default())).contains("bundle_id"));
    }
}
