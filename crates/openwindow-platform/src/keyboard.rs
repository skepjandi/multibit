//! Key remapping backend contract (the Karabiner-Elements idea): the OS delivers every
//! keyboard / pointer-button event to a [`KeyHandler`], which decides whether the original passes
//! through and which synthetic events are posted instead.
//!
//! The types here are OS-neutral. Keys are identified by HID usage (page + usage), exactly as
//! Karabiner-Elements does, so a `karabiner.json` key name maps to one [`Key`] on every OS.
//! Each OS translates [`Key`] to its own key codes.

use crate::PlatformError;

/// The HID usage page a [`Key`] belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyKind {
    /// Keyboard/Keypad page (0x07): letters, digits, modifiers (0xE0..=0xE7), F-keys...
    Keyboard,
    /// Consumer page (0x0C): media, volume, brightness...
    Consumer,
    /// Apple vendor keyboard page (0xFF01): Mission Control, Launchpad, Spotlight...
    AppleKeyboard,
    /// Apple vendor top-case page (0x00FF): the Fn key, keyboard illumination...
    AppleTopCase,
    /// Button page (0x09): `code` is the 1-based button number (1 = left, 2 = right, 3 = middle).
    Button,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub kind: KeyKind,
    pub code: u16,
}

impl Key {
    pub const fn keyboard(code: u16) -> Self {
        Self {
            kind: KeyKind::Keyboard,
            code,
        }
    }

    pub const fn button(number: u16) -> Self {
        Self {
            kind: KeyKind::Button,
            code: number,
        }
    }

    /// The modifier this key is, when it is one of the eight keyboard modifier keys or Fn.
    pub fn modifier(self) -> Option<ModFlags> {
        match (self.kind, self.code) {
            (KeyKind::Keyboard, 0xE0 | 0xE4) => Some(ModFlags::CONTROL),
            (KeyKind::Keyboard, 0xE1 | 0xE5) => Some(ModFlags::SHIFT),
            (KeyKind::Keyboard, 0xE2 | 0xE6) => Some(ModFlags::OPTION),
            (KeyKind::Keyboard, 0xE3 | 0xE7) => Some(ModFlags::COMMAND),
            (KeyKind::AppleTopCase, 0x03) => Some(ModFlags::FN),
            _ => None,
        }
    }
}

/// Modifier state attached to posted events. Left/right are not distinguished: no OS event
/// carries that in its generic modifier flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModFlags(pub u8);

impl ModFlags {
    pub const NONE: Self = Self(0);
    pub const CONTROL: Self = Self(1);
    pub const SHIFT: Self = Self(2);
    pub const OPTION: Self = Self(4);
    pub const COMMAND: Self = Self(8);
    pub const FN: Self = Self(16);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// One physical key / button transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputEvent {
    pub key: Key,
    pub down: bool,
    /// OS key auto-repeat of a held key (only ever with `down`).
    pub repeat: bool,
    /// The OS keyboard type (ANSI / ISO / JIS), when the event carries one.
    pub keyboard_type: Option<KeyboardType>,
    /// Monotonic milliseconds.
    pub time_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardType {
    Ansi,
    Iso,
    Jis,
}

/// What the backend must do for one input event.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Handled {
    /// `true`: deliver the original event, with its modifier flags replaced by `flags`.
    /// `false`: swallow it.
    pub pass: bool,
    pub flags: ModFlags,
    pub actions: Vec<InputAction>,
}

/// Synthetic input the backend posts.
#[derive(Debug, Clone, PartialEq)]
pub enum InputAction {
    /// Key / consumer / button transition. `flags` is the modifier state the event carries.
    Key {
        key: Key,
        down: bool,
        repeat: bool,
        flags: ModFlags,
    },
    /// Relative pointer movement and scrolling (positive `vertical` scrolls up).
    Pointer {
        dx: i32,
        dy: i32,
        vertical: i32,
        horizontal: i32,
    },
    /// Absolute cursor position in global points; `screen` is the display index when the
    /// position is relative to one display.
    SetCursor {
        x: f64,
        y: f64,
        screen: Option<u32>,
    },
    DoubleClick {
        button: u16,
    },
}

/// Runs on the backend's event thread: it must return quickly and never block.
pub trait KeyHandler: Send + 'static {
    fn input(&mut self, event: InputEvent) -> Handled;
    /// Pointer motion in points; only `pass`/`actions` matter (e.g. motion converted to scroll).
    fn motion(&mut self, dx: i32, dy: i32, time_ms: u64) -> Handled;
    /// Called about every 10 ms for timers (hold thresholds, delayed actions, mouse keys).
    fn tick(&mut self, time_ms: u64) -> Vec<InputAction>;
}

/// Keeps the keyboard interception running; dropping it releases every key the backend still
/// holds down and stops the listener.
// The field is never read: it exists so that dropping the guard drops the backend handle.
#[allow(dead_code)]
pub struct KeyboardGuard(Box<dyn std::any::Any + Send>);

impl KeyboardGuard {
    pub fn new<T: Send + 'static>(inner: T) -> Self {
        Self(Box::new(inner))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppInfo {
    pub bundle_id: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InputSourceInfo {
    pub id: Option<String>,
    pub mode_id: Option<String>,
    pub languages: Vec<String>,
}

pub trait KeyboardBackend: Send + Sync {
    fn start(&self, handler: Box<dyn KeyHandler>) -> Result<KeyboardGuard, PlatformError>;

    fn frontmost_app(&self) -> Result<Option<AppInfo>, PlatformError> {
        Err(PlatformError::Unsupported("frontmost application"))
    }

    fn input_source(&self) -> Result<Option<InputSourceInfo>, PlatformError> {
        Err(PlatformError::Unsupported("input source"))
    }
}

pub struct UnsupportedKeyboard(pub &'static str);

impl KeyboardBackend for UnsupportedKeyboard {
    fn start(&self, _handler: Box<dyn KeyHandler>) -> Result<KeyboardGuard, PlatformError> {
        Err(PlatformError::Unsupported(self.0))
    }
}
