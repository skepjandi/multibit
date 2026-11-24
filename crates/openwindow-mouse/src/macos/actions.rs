//! One-shot actions: keyboard shortcuts and the system actions.
//!
//! Mechanism per [`SystemAction`] (the choice is the most robust one that needs no private
//! API; "shortcut" entries depend on the user not having rebound that system shortcut):
//!
//! | action                   | mechanism                                                    |
//! |--------------------------|--------------------------------------------------------------|
//! | MissionControl           | `open -a "Mission Control"`                                  |
//! | AppExpose                | shortcut Ctrl+Down                                           |
//! | ShowDesktop              | F11 key code with the Fn flag (how the system registers it)  |
//! | Launchpad                | `open -a Launchpad`, falling back to `open -a Apps` (macOS 26)|
//! | SpaceLeft / SpaceRight   | shortcut Ctrl+Left / Ctrl+Right                              |
//! | LookUp                   | shortcut Ctrl+Cmd+D                                          |
//! | SmartZoom                | no public API: toggles Cmd+= and Cmd+0 (zoom in / actual size)|
//! | Back / Forward           | Cmd+[ / Cmd+]                                                |
//! | ZoomIn / ZoomOut         | Cmd+= / Cmd+-                                                |
//! | NotificationCenter       | AppleScript click on the menu-bar clock (needs Automation)   |
//! | ControlCenter            | AppleScript click on the Control Center menu-bar item        |
//! | Spotlight                | shortcut Cmd+Space                                           |
//! | Siri                     | `open -a Siri`                                               |
//! | Dictation                | double tap of the Fn/Globe key (the default dictation shortcut)|
//! | EmojiPicker              | shortcut Ctrl+Cmd+Space                                      |
//! | Screenshot               | shortcut Cmd+Shift+4                                         |
//! | LockScreen               | shortcut Ctrl+Cmd+Q                                          |
//! | media / volume / bright. | `NSSystemDefined` HID aux key events (subtype 8)             |
//!
//! Anything that cannot be carried out is reported once on stderr; it never panics and never
//! fails `apply`.

use super::keys::{self, aux, KeyStroke, COMMAND, CONTROL, SECONDARY_FN, SHIFT};
use super::post;
use crate::model::SystemAction;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

const OPEN: &str = "/usr/bin/open";
const OSASCRIPT: &str = "/usr/bin/osascript";
const FN_DOUBLE_TAP_GAP: Duration = Duration::from_millis(120);

const KEY_LEFT: u16 = 0x7B;
const KEY_RIGHT: u16 = 0x7C;
const KEY_DOWN: u16 = 0x7D;
const KEY_F11: u16 = 0x67;
const KEY_D: u16 = 0x02;
const KEY_Q: u16 = 0x0C;
const KEY_SPACE: u16 = 0x31;
const KEY_4: u16 = 0x15;
const KEY_0: u16 = 0x1D;
const KEY_EQUAL: u16 = 0x18;
const KEY_MINUS: u16 = 0x1B;
const KEY_LBRACKET: u16 = 0x21;
const KEY_RBRACKET: u16 = 0x1E;

const CLOCK_SCRIPT: &str = r#"tell application "System Events" to tell process "ControlCenter" to click menu bar item "Clock" of menu bar 1"#;
const CONTROL_CENTER_SCRIPT: &str = r#"tell application "System Events" to tell process "ControlCenter" to click menu bar item "Control Center" of menu bar 1"#;

/// How an action is carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Stroke(KeyStroke),
    Aux(u32),
    /// `open -a` each name until one succeeds.
    OpenApp(&'static [&'static str]),
    Script(&'static str),
    SmartZoom,
    DictationKey,
}

pub fn plan(action: SystemAction) -> Plan {
    use SystemAction as A;
    let stroke = |code, flags| Plan::Stroke(KeyStroke::new(code, flags));
    match action {
        A::MissionControl => Plan::OpenApp(&["Mission Control"]),
        A::AppExpose => stroke(KEY_DOWN, CONTROL),
        A::ShowDesktop => stroke(KEY_F11, SECONDARY_FN),
        A::Launchpad => Plan::OpenApp(&["Launchpad", "Apps"]),
        A::SpaceLeft => stroke(KEY_LEFT, CONTROL),
        A::SpaceRight => stroke(KEY_RIGHT, CONTROL),
        A::LookUp => stroke(KEY_D, CONTROL | COMMAND),
        A::SmartZoom => Plan::SmartZoom,
        A::Back => stroke(KEY_LBRACKET, COMMAND),
        A::Forward => stroke(KEY_RBRACKET, COMMAND),
        A::ZoomIn => stroke(KEY_EQUAL, COMMAND),
        A::ZoomOut => stroke(KEY_MINUS, COMMAND),
        A::NotificationCenter => Plan::Script(CLOCK_SCRIPT),
        A::ControlCenter => Plan::Script(CONTROL_CENTER_SCRIPT),
        A::Spotlight => stroke(KEY_SPACE, COMMAND),
        A::Siri => Plan::OpenApp(&["Siri"]),
        A::Dictation => Plan::DictationKey,
        A::EmojiPicker => stroke(KEY_SPACE, CONTROL | COMMAND),
        A::Screenshot => stroke(KEY_4, COMMAND | SHIFT),
        A::LockScreen => stroke(KEY_Q, CONTROL | COMMAND),
        A::PlayPause => Plan::Aux(aux::PLAY),
        A::NextTrack => Plan::Aux(aux::NEXT),
        A::PreviousTrack => Plan::Aux(aux::PREVIOUS),
        A::VolumeUp => Plan::Aux(aux::SOUND_UP),
        A::VolumeDown => Plan::Aux(aux::SOUND_DOWN),
        A::Mute => Plan::Aux(aux::MUTE),
        A::BrightnessUp => Plan::Aux(aux::BRIGHTNESS_UP),
        A::BrightnessDown => Plan::Aux(aux::BRIGHTNESS_DOWN),
    }
}

/// Prints `message` the first time `key` is seen.
fn report_once(key: &str, message: &str) {
    static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.iter().any(|k| k == key) {
        seen.push(key.to_owned());
        eprintln!("openwindow-mouse: {message}");
    }
}

pub fn run_shortcut(shortcut: &str) {
    match keys::parse_shortcut(shortcut) {
        Ok(stroke) => post::key_press(stroke),
        Err(err) => report_once(
            &format!("shortcut:{shortcut}"),
            &format!("cannot press `{shortcut}`: {err}"),
        ),
    }
}

pub fn run_system(action: SystemAction) {
    match plan(action) {
        Plan::Stroke(stroke) => post::key_press(stroke),
        Plan::Aux(key) => {
            if !post::aux_press(key) {
                report_once("aux", "cannot create the media key event");
            }
        }
        Plan::OpenApp(names) => background(&format!("{action:?}"), move || open_first(names)),
        Plan::Script(script) => background(&format!("{action:?}"), move || run_script(script)),
        Plan::SmartZoom => smart_zoom(),
        Plan::DictationKey => background("Dictation", || {
            post::fn_key(true);
            post::fn_key(false);
            thread::sleep(FN_DOUBLE_TAP_GAP);
            post::fn_key(true);
            post::fn_key(false);
            Ok(())
        }),
    }
}

/// Process spawning and sleeping must not block the event tap.
fn background(name: &str, job: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let label = name.to_owned();
    let result = thread::Builder::new()
        .name("openwindow-mouse-action".into())
        .spawn(move || {
            if let Err(err) = job() {
                report_once(&label, &format!("{label} failed: {err}"));
            }
        });
    if let Err(err) = result {
        report_once("spawn", &format!("cannot start an action thread: {err}"));
    }
}

fn open_first(names: &[&str]) -> Result<(), String> {
    let mut last = String::new();
    for name in names {
        match Command::new(OPEN).arg("-a").arg(name).output() {
            Ok(out) if out.status.success() => return Ok(()),
            Ok(out) => last = String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            Err(err) => last = err.to_string(),
        }
    }
    Err(last)
}

fn run_script(script: &str) -> Result<(), String> {
    let out = Command::new(OSASCRIPT)
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// Smart zoom is a private trackpad gesture; alternate zooming in and back to actual size.
fn smart_zoom() {
    static ZOOMED: AtomicBool = AtomicBool::new(false);
    let zoomed = ZOOMED.fetch_xor(true, Ordering::Relaxed);
    let code = if zoomed { KEY_0 } else { KEY_EQUAL };
    post::key_press(KeyStroke::new(code, COMMAND));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_action_has_a_plan() {
        use SystemAction as A;
        for action in [
            A::MissionControl,
            A::AppExpose,
            A::ShowDesktop,
            A::Launchpad,
            A::SpaceLeft,
            A::SpaceRight,
            A::LookUp,
            A::SmartZoom,
            A::Back,
            A::Forward,
            A::ZoomIn,
            A::ZoomOut,
            A::NotificationCenter,
            A::ControlCenter,
            A::Spotlight,
            A::Siri,
            A::Dictation,
            A::EmojiPicker,
            A::Screenshot,
            A::LockScreen,
            A::PlayPause,
            A::NextTrack,
            A::PreviousTrack,
            A::VolumeUp,
            A::VolumeDown,
            A::Mute,
            A::BrightnessUp,
            A::BrightnessDown,
        ] {
            let _ = plan(action);
        }
    }

    #[test]
    fn shortcuts_match_the_system_defaults() {
        assert_eq!(
            plan(SystemAction::Back),
            Plan::Stroke(keys::parse_shortcut("cmd+lbracket").expect("chord"))
        );
        assert_eq!(
            plan(SystemAction::Screenshot),
            Plan::Stroke(keys::parse_shortcut("cmd+shift+4").expect("chord"))
        );
        assert_eq!(
            plan(SystemAction::SpaceLeft),
            Plan::Stroke(keys::parse_shortcut("ctrl+left").expect("chord"))
        );
        assert_eq!(
            plan(SystemAction::EmojiPicker),
            Plan::Stroke(keys::parse_shortcut("ctrl+cmd+space").expect("chord"))
        );
        assert_eq!(
            plan(SystemAction::LockScreen),
            Plan::Stroke(keys::parse_shortcut("ctrl+cmd+q").expect("chord"))
        );
        assert_eq!(
            plan(SystemAction::ZoomOut),
            Plan::Stroke(keys::parse_shortcut("cmd+minus").expect("chord"))
        );
    }

    #[test]
    fn media_actions_use_aux_keys() {
        assert_eq!(plan(SystemAction::VolumeUp), Plan::Aux(aux::SOUND_UP));
        assert_eq!(
            plan(SystemAction::BrightnessDown),
            Plan::Aux(aux::BRIGHTNESS_DOWN)
        );
        assert_eq!(plan(SystemAction::PlayPause), Plan::Aux(aux::PLAY));
    }
}
