//! macOS key remapping backend: an active `CGEventTap` on its own thread feeds every key,
//! modifier, mouse-button, pointer-motion and media-key event to a [`KeyHandler`], which says
//! whether the original passes (with replaced modifier flags) and which synthetic input to post.
//!
//! * Needs the Accessibility permission (active tap) and Input Monitoring; `start` reports which
//!   one is missing as [`PlatformError::PermissionDenied`].
//! * The tap is created through raw `CGEventTapCreate` (not the `core-graphics` wrapper) because
//!   system-defined events (type 14, media / brightness keys) are not representable in its
//!   `CGEventType` enum and handing the callback an unknown discriminant would be UB.
//! * Keys are identified by HID usage ([`Key`]); [`key_from_mac`] / [`mac_from_key`] translate
//!   from / to macOS virtual key codes.
//! * Every event this module posts carries [`SELF_TAG`] in `EVENT_SOURCE_USER_DATA` (and our pid
//!   as the source pid); the tap passes those through untouched and never shows them to the
//!   handler, so there is no feedback loop.
//! * Dropping the [`KeyboardGuard`] stops the thread and, before it exits, releases every key,
//!   modifier, media key and mouse button the backend still holds down.
//!
//! Limitations (also see the report in the PR description):
//! * Modifier events (`FlagsChanged`) carry no up/down: it is derived from the device-dependent
//!   flag bits, falling back to toggling the tracked state when an event has none.
//! * Caps Lock is a lock, not a held key: the OS reports one event per state change, mapped to
//!   `down` when the lock turns on and `up` when it turns off. Posting a Caps Lock `FlagsChanged`
//!   is best effort: apps see the flag, but the system's lock state is not toggled.
//! * Media / brightness / illumination keys are read and posted as NX system-defined events
//!   (subtype 8) through `NSEvent` via `objc2`. Keys whose `data1` code is not in [`AUX_KEYS`]
//!   (and every other subtype) pass through untouched. Some Macs deliver the built-in brightness
//!   keys on a path no event tap can see; those cannot be remapped.
//! * Keys of the Apple vendor keyboard page (Mission Control, Launchpad...) have no clean NX
//!   mapping and are skipped (counted in [`dropped_actions`]).
//! * Handler actions are posted from inside the tap callback, so when the original also passes,
//!   the relative order of the original and the posted events is up to the window server.
//! * The horizontal component of `InputAction::Pointer` goes straight to the CG scroll event's
//!   second wheel axis (macOS: positive = scroll left).

use crate::keyboard::{
    AppInfo, Handled, InputAction, InputEvent, InputSourceInfo, Key, KeyHandler, KeyKind,
    KeyboardBackend, KeyboardGuard, KeyboardType, ModFlags,
};
use crate::PlatformError;
use accessibility_sys::AXIsProcessTrusted;
use core_foundation::base::TCFType;
use core_foundation::mach_port::{CFMachPort, CFMachPortRef};
use core_foundation::runloop::{kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFRunLoop};
use core_graphics::display::CGDisplay;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use foreign_types::ForeignType;
use objc2::encode::{Encode, Encoding, RefEncode};
use objc2::msg_send;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::Command;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Marks events posted by this backend ("owKBRD").
const SELF_TAG: i64 = 0x6F77_4B42_5244;
/// How often the tap thread calls [`KeyHandler::tick`].
const TICK: Duration = Duration::from_millis(10);

static DROPPED_ACTIONS: AtomicU64 = AtomicU64::new(0);

/// Number of [`InputAction`]s that could not be posted (key with no macOS equivalent, display
/// index out of range, failed event creation...).
// Exposed for the daemon's diagnostics; nothing in this crate reads it outside tests.
#[allow(dead_code)]
pub(crate) fn dropped_actions() -> u64 {
    DROPPED_ACTIONS.load(Ordering::Relaxed)
}

fn count_dropped() {
    DROPPED_ACTIONS.fetch_add(1, Ordering::Relaxed);
}

// ---- FFI -------------------------------------------------------------------------------------

#[repr(C)]
struct OpaqueCgEvent {
    _private: [u8; 0],
}

// SAFETY: the encoding is that of `CGEventRef` (`^{__CGEvent=}`).
unsafe impl RefEncode for OpaqueCgEvent {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CGEvent", &[]));
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NsPoint {
    x: f64,
    y: f64,
}

// SAFETY: layout and encoding match `NSPoint` / `CGPoint` (`{CGPoint=dd}`).
unsafe impl Encode for NsPoint {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[Encoding::Double, Encoding::Double]);
}

type TapCallback = unsafe extern "C" fn(
    proxy: *mut c_void,
    kind: u32,
    event: *mut c_void,
    user_info: *mut c_void,
) -> *mut c_void;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: TapCallback,
        user_info: *mut c_void,
    ) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn CGEventPost(tap: u32, event: *mut OpaqueCgEvent);
    fn CGEventSetIntegerValueField(event: *mut OpaqueCgEvent, field: u32, value: i64);
    fn CGEventCreateScrollWheelEvent2(
        source: *mut c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        wheel2: i32,
        wheel3: i32,
    ) -> *mut c_void;
    fn CGEventSourceFlagsState(state_id: i32) -> u64;
    fn CGEventSourceButtonState(state_id: i32, button: u32) -> bool;
    fn CGSetLocalEventsSuppressionInterval(seconds: f64) -> i32;
}

// `NSEvent` lives in AppKit; linking it makes the class available to `AnyClass::get`.
#[link(name = "AppKit", kind = "framework")]
extern "C" {}

const TAP_SESSION: u32 = 1;
const TAP_HEAD_INSERT: u32 = 0;
const TAP_DEFAULT: u32 = 0;
const POST_HID: u32 = 0;
const TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;
const HID_SYSTEM_STATE: i32 = 1;

const EV_LEFT_DOWN: u32 = 1;
const EV_LEFT_UP: u32 = 2;
const EV_RIGHT_DOWN: u32 = 3;
const EV_RIGHT_UP: u32 = 4;
const EV_MOUSE_MOVED: u32 = 5;
const EV_LEFT_DRAGGED: u32 = 6;
const EV_RIGHT_DRAGGED: u32 = 7;
const EV_KEY_DOWN: u32 = 10;
const EV_KEY_UP: u32 = 11;
const EV_FLAGS_CHANGED: u32 = 12;
const EV_SYSTEM_DEFINED: u32 = 14;
const EV_OTHER_DOWN: u32 = 25;
const EV_OTHER_UP: u32 = 26;
const EV_OTHER_DRAGGED: u32 = 27;

const TAPPED_EVENTS: [u32; 14] = [
    EV_LEFT_DOWN,
    EV_LEFT_UP,
    EV_RIGHT_DOWN,
    EV_RIGHT_UP,
    EV_MOUSE_MOVED,
    EV_LEFT_DRAGGED,
    EV_RIGHT_DRAGGED,
    EV_KEY_DOWN,
    EV_KEY_UP,
    EV_FLAGS_CHANGED,
    EV_SYSTEM_DEFINED,
    EV_OTHER_DOWN,
    EV_OTHER_UP,
    EV_OTHER_DRAGGED,
];

// ---- flags -----------------------------------------------------------------------------------

const F_ALPHA_SHIFT: u64 = 0x0001_0000;
const F_SHIFT: u64 = 0x0002_0000;
const F_CONTROL: u64 = 0x0004_0000;
const F_ALTERNATE: u64 = 0x0008_0000;
const F_COMMAND: u64 = 0x0010_0000;
const F_SECONDARY_FN: u64 = 0x0080_0000;
/// The modifier bits a [`Handled`] result replaces; every other bit is preserved.
const MOD_BITS: u64 = F_SHIFT | F_CONTROL | F_ALTERNATE | F_COMMAND | F_SECONDARY_FN;

const MOD_PAIRS: [(ModFlags, u64); 5] = [
    (ModFlags::CONTROL, F_CONTROL),
    (ModFlags::SHIFT, F_SHIFT),
    (ModFlags::OPTION, F_ALTERNATE),
    (ModFlags::COMMAND, F_COMMAND),
    (ModFlags::FN, F_SECONDARY_FN),
];

fn mods_to_cg(mods: ModFlags) -> u64 {
    MOD_PAIRS
        .iter()
        .filter(|(m, _)| mods.contains(*m))
        .fold(0, |acc, (_, bit)| acc | bit)
}

#[cfg(test)]
fn cg_to_mods(bits: u64) -> ModFlags {
    MOD_PAIRS
        .iter()
        .filter(|(_, bit)| bits & bit != 0)
        .fold(ModFlags::NONE, |acc, (m, _)| acc.with(*m))
}

/// `orig` with only its modifier bits replaced by `mods`.
fn replace_mods(orig: u64, mods: ModFlags) -> u64 {
    (orig & !MOD_BITS) | mods_to_cg(mods)
}

/// A modifier-like key whose state arrives in `FlagsChanged` events.
struct FlagKey {
    mac: u16,
    /// Device-dependent bit (`NX_DEVICE*KEYMASK`) that is set while this physical key is down.
    device: u64,
    /// Device-independent bit shared with the sibling key.
    generic: u64,
    /// Device bit of the other-side key of the pair (0 when there is none).
    sibling: u64,
}

const FLAG_KEYS: [FlagKey; 8] = [
    FlagKey {
        mac: 0x3B,
        device: 0x0001,
        generic: F_CONTROL,
        sibling: 0x2000,
    },
    FlagKey {
        mac: 0x38,
        device: 0x0002,
        generic: F_SHIFT,
        sibling: 0x0004,
    },
    FlagKey {
        mac: 0x3C,
        device: 0x0004,
        generic: F_SHIFT,
        sibling: 0x0002,
    },
    FlagKey {
        mac: 0x37,
        device: 0x0008,
        generic: F_COMMAND,
        sibling: 0x0010,
    },
    FlagKey {
        mac: 0x36,
        device: 0x0010,
        generic: F_COMMAND,
        sibling: 0x0008,
    },
    FlagKey {
        mac: 0x3A,
        device: 0x0020,
        generic: F_ALTERNATE,
        sibling: 0x0040,
    },
    FlagKey {
        mac: 0x3D,
        device: 0x0040,
        generic: F_ALTERNATE,
        sibling: 0x0020,
    },
    FlagKey {
        mac: 0x3E,
        device: 0x2000,
        generic: F_CONTROL,
        sibling: 0x0001,
    },
];
const MAC_CAPS_LOCK: u16 = 0x39;
const MAC_FN: u16 = 0x3F;

/// Whether the key with virtual key code `code` is down after a `FlagsChanged` event carrying
/// `flags`, given whether it was down before. `None` when `code` is not a flag key.
fn flag_key_down(code: u16, flags: u64, was_down: bool) -> Option<bool> {
    match code {
        MAC_FN => return Some(flags & F_SECONDARY_FN != 0),
        MAC_CAPS_LOCK => return Some(flags & F_ALPHA_SHIFT != 0),
        _ => {}
    }
    let key = FLAG_KEYS.iter().find(|k| k.mac == code)?;
    Some(if flags & key.device != 0 {
        true
    } else if flags & key.generic == 0 || flags & key.sibling != 0 {
        false
    } else {
        // The generic bit is set and no device bit explains it: the event came without
        // device-dependent bits (synthetic), so all that is left is a toggle.
        !was_down
    })
}

fn is_flag_key(code: u16) -> bool {
    code == MAC_FN || code == MAC_CAPS_LOCK || FLAG_KEYS.iter().any(|k| k.mac == code)
}

// ---- key tables ------------------------------------------------------------------------------

/// macOS virtual key code -> HID Keyboard-page usage, for every key except Fn.
const KEY_TABLE: &[(u16, u16)] = &[
    (0x00, 0x04), // A
    (0x01, 0x16), // S
    (0x02, 0x07), // D
    (0x03, 0x09), // F
    (0x04, 0x0B), // H
    (0x05, 0x0A), // G
    (0x06, 0x1D), // Z
    (0x07, 0x1B), // X
    (0x08, 0x06), // C
    (0x09, 0x19), // V
    (0x0A, 0x64), // ISO section -> non-US backslash
    (0x0B, 0x05), // B
    (0x0C, 0x14), // Q
    (0x0D, 0x1A), // W
    (0x0E, 0x08), // E
    (0x0F, 0x15), // R
    (0x10, 0x1C), // Y
    (0x11, 0x17), // T
    (0x12, 0x1E), // 1
    (0x13, 0x1F), // 2
    (0x14, 0x20), // 3
    (0x15, 0x21), // 4
    (0x16, 0x23), // 6
    (0x17, 0x22), // 5
    (0x18, 0x2E), // =
    (0x19, 0x26), // 9
    (0x1A, 0x24), // 7
    (0x1B, 0x2D), // -
    (0x1C, 0x25), // 8
    (0x1D, 0x27), // 0
    (0x1E, 0x30), // ]
    (0x1F, 0x12), // O
    (0x20, 0x18), // U
    (0x21, 0x2F), // [
    (0x22, 0x0C), // I
    (0x23, 0x13), // P
    (0x24, 0x28), // Return
    (0x25, 0x0F), // L
    (0x26, 0x0D), // J
    (0x27, 0x34), // '
    (0x28, 0x0E), // K
    (0x29, 0x33), // ;
    (0x2A, 0x31), // \
    (0x2B, 0x36), // ,
    (0x2C, 0x38), // /
    (0x2D, 0x11), // N
    (0x2E, 0x10), // M
    (0x2F, 0x37), // .
    (0x30, 0x2B), // Tab
    (0x31, 0x2C), // Space
    (0x32, 0x35), // `
    (0x33, 0x2A), // Delete (backspace)
    (0x35, 0x29), // Escape
    (0x36, 0xE7), // Right Command
    (0x37, 0xE3), // Left Command
    (0x38, 0xE1), // Left Shift
    (0x39, 0x39), // Caps Lock
    (0x3A, 0xE2), // Left Option
    (0x3B, 0xE0), // Left Control
    (0x3C, 0xE5), // Right Shift
    (0x3D, 0xE6), // Right Option
    (0x3E, 0xE4), // Right Control
    (0x40, 0x6C), // F17
    (0x41, 0x63), // Keypad .
    (0x43, 0x55), // Keypad *
    (0x45, 0x57), // Keypad +
    (0x47, 0x53), // Keypad Clear (num lock)
    (0x48, 0x80), // Volume up (keyboard page)
    (0x49, 0x81), // Volume down
    (0x4A, 0x7F), // Mute
    (0x4B, 0x54), // Keypad /
    (0x4C, 0x58), // Keypad Enter
    (0x4E, 0x56), // Keypad -
    (0x4F, 0x6D), // F18
    (0x50, 0x6E), // F19
    (0x51, 0x67), // Keypad =
    (0x52, 0x62), // Keypad 0
    (0x53, 0x59), // Keypad 1
    (0x54, 0x5A), // Keypad 2
    (0x55, 0x5B), // Keypad 3
    (0x56, 0x5C), // Keypad 4
    (0x57, 0x5D), // Keypad 5
    (0x58, 0x5E), // Keypad 6
    (0x59, 0x5F), // Keypad 7
    (0x5A, 0x6F), // F20
    (0x5B, 0x60), // Keypad 8
    (0x5C, 0x61), // Keypad 9
    (0x5D, 0x89), // JIS yen (international3)
    (0x5E, 0x87), // JIS underscore (international1)
    (0x5F, 0x85), // JIS keypad comma
    (0x60, 0x3E), // F5
    (0x61, 0x3F), // F6
    (0x62, 0x40), // F7
    (0x63, 0x3C), // F3
    (0x64, 0x41), // F8
    (0x65, 0x42), // F9
    (0x66, 0x91), // JIS eisu (lang2)
    (0x67, 0x44), // F11
    (0x68, 0x90), // JIS kana (lang1)
    (0x69, 0x68), // F13
    (0x6A, 0x6B), // F16
    (0x6B, 0x69), // F14
    (0x6D, 0x43), // F10
    (0x6E, 0x65), // Menu (application)
    (0x6F, 0x45), // F12
    (0x71, 0x6A), // F15
    (0x72, 0x49), // Help (insert)
    (0x73, 0x4A), // Home
    (0x74, 0x4B), // Page Up
    (0x75, 0x4C), // Forward Delete
    (0x76, 0x3D), // F4
    (0x77, 0x4D), // End
    (0x78, 0x3B), // F2
    (0x79, 0x4E), // Page Down
    (0x7A, 0x3A), // F1
    (0x7B, 0x50), // Left
    (0x7C, 0x4F), // Right
    (0x7D, 0x51), // Down
    (0x7E, 0x52), // Up
];

const FN_KEY: Key = Key {
    kind: KeyKind::AppleTopCase,
    code: 0x03,
};

/// The HID key for a macOS virtual key code.
pub(crate) fn key_from_mac(code: u16) -> Option<Key> {
    if code == MAC_FN {
        return Some(FN_KEY);
    }
    KEY_TABLE
        .iter()
        .find(|(mac, _)| *mac == code)
        .map(|(_, hid)| Key::keyboard(*hid))
}

/// The macOS virtual key code that produces `key`.
pub(crate) fn mac_from_key(key: Key) -> Option<u16> {
    match key.kind {
        KeyKind::AppleTopCase if key == FN_KEY => Some(MAC_FN),
        KeyKind::Keyboard => KEY_TABLE
            .iter()
            .find(|(_, hid)| *hid == key.code)
            .map(|(mac, _)| *mac),
        _ => None,
    }
}

/// NX aux-control key code (`NX_KEYTYPE_*`) -> HID key.
const AUX_KEYS: &[(u8, KeyKind, u16)] = &[
    (0, KeyKind::Consumer, 0xE9),      // sound up -> volume increment
    (1, KeyKind::Consumer, 0xEA),      // sound down -> volume decrement
    (2, KeyKind::Consumer, 0x6F),      // brightness up
    (3, KeyKind::Consumer, 0x70),      // brightness down
    (7, KeyKind::Consumer, 0xE2),      // mute
    (14, KeyKind::Consumer, 0xB8),     // eject
    (16, KeyKind::Consumer, 0xCD),     // play / pause
    (17, KeyKind::Consumer, 0xB5),     // next track
    (18, KeyKind::Consumer, 0xB6),     // previous track
    (19, KeyKind::Consumer, 0xB3),     // fast forward
    (20, KeyKind::Consumer, 0xB4),     // rewind
    (21, KeyKind::AppleTopCase, 0x08), // keyboard illumination up
    (22, KeyKind::AppleTopCase, 0x09), // keyboard illumination down
    (23, KeyKind::AppleTopCase, 0x07), // keyboard illumination toggle
];

fn aux_key(code: u8) -> Option<Key> {
    AUX_KEYS
        .iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, kind, usage)| Key {
            kind: *kind,
            code: *usage,
        })
}

fn aux_code(key: Key) -> Option<u8> {
    AUX_KEYS
        .iter()
        .find(|(_, kind, usage)| *kind == key.kind && *usage == key.code)
        .map(|(c, _, _)| *c)
}

/// A decoded NX aux-control event.
#[derive(Debug, PartialEq, Eq)]
struct AuxEvent {
    code: u8,
    down: bool,
    repeat: bool,
}

/// Decode `NSEvent.data1` of a subtype-8 system-defined event.
fn decode_aux(data1: isize) -> Option<AuxEvent> {
    let code = u8::try_from((data1 >> 16) & 0xFFFF).ok()?;
    let down = match (data1 >> 8) & 0xFF {
        0xA => true,
        0xB => false,
        _ => return None,
    };
    Some(AuxEvent {
        code,
        down,
        repeat: down && data1 & 1 != 0,
    })
}

fn encode_aux(code: u8, down: bool, repeat: bool) -> isize {
    let state: isize = if down { 0xA } else { 0xB };
    ((code as isize) << 16) | (state << 8) | isize::from(down && repeat)
}

/// Read a system-defined `CGEvent` as an aux-control key event, via `NSEvent`.
///
/// # Safety
/// `event` must be a valid `CGEventRef`.
unsafe fn read_system_defined(event: *mut c_void) -> Option<AuxEvent> {
    autoreleasepool(|_| {
        let class = AnyClass::get(c"NSEvent")?;
        let ns: Option<Retained<AnyObject>> =
            msg_send![class, eventWithCGEvent: event as *mut OpaqueCgEvent];
        let ns = ns?;
        let subtype: i16 = msg_send![&*ns, subtype];
        if subtype != 8 {
            return None;
        }
        let data1: isize = msg_send![&*ns, data1];
        decode_aux(data1)
    })
}

/// Build an NX aux-control `NSEvent`, hand its `CGEvent` to `f` (valid only inside `f`).
fn with_aux_cg_event<R>(
    code: u8,
    down: bool,
    repeat: bool,
    flags: u64,
    f: impl FnOnce(*mut OpaqueCgEvent) -> R,
) -> Option<R> {
    autoreleasepool(|_| {
        let class = AnyClass::get(c"NSEvent")?;
        let state_flags: usize = if down { 0xA00 } else { 0xB00 };
        let modifier_flags = state_flags | (flags as usize);
        let ns: Option<Retained<AnyObject>> = unsafe {
            msg_send![
                class,
                otherEventWithType: 14usize,
                location: NsPoint { x: 0.0, y: 0.0 },
                modifierFlags: modifier_flags,
                timestamp: 0.0f64,
                windowNumber: 0isize,
                context: ptr::null::<AnyObject>(),
                subtype: 8i16,
                data1: encode_aux(code, down, repeat),
                data2: -1isize
            ]
        };
        let ns = ns?;
        let cg: *mut OpaqueCgEvent = unsafe { msg_send![&*ns, CGEvent] };
        if cg.is_null() {
            None
        } else {
            Some(f(cg))
        }
    })
}

// ---- poster ----------------------------------------------------------------------------------

/// Posts synthetic input and remembers what it holds down.
struct Poster {
    source: CGEventSource,
    held: HashSet<Key>,
}

impl Poster {
    fn new() -> Result<Self, ()> {
        Ok(Self {
            source: CGEventSource::new(CGEventSourceStateID::Private)?,
            held: HashSet::new(),
        })
    }

    fn run(&mut self, actions: &[InputAction]) {
        for action in actions {
            self.apply(action);
        }
    }

    fn apply(&mut self, action: &InputAction) {
        let ok = match action {
            InputAction::Key {
                key,
                down,
                repeat,
                flags,
            } => self.key(*key, *down, *repeat, *flags),
            InputAction::Pointer {
                dx,
                dy,
                vertical,
                horizontal,
            } => self.pointer(*dx, *dy, *vertical, *horizontal),
            InputAction::SetCursor { x, y, screen } => self.set_cursor(*x, *y, *screen),
            InputAction::DoubleClick { button } => self.double_click(*button),
        };
        if !ok {
            count_dropped();
        }
    }

    /// Tag and post a CGEvent.
    fn finish(&self, event: &CGEvent) -> bool {
        event.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, SELF_TAG);
        event.post(CGEventTapLocation::HID);
        true
    }

    fn caps_state(&self) -> u64 {
        // SAFETY: plain query of the HID system state.
        unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) & F_ALPHA_SHIFT }
    }

    /// Device-dependent bits of the modifier keys this backend currently holds.
    fn held_device_bits(&self) -> u64 {
        FLAG_KEYS
            .iter()
            .filter(|fk| key_from_mac(fk.mac).is_some_and(|k| self.held.contains(&k)))
            .fold(0, |acc, fk| acc | fk.device)
    }

    fn key(&mut self, key: Key, down: bool, repeat: bool, flags: ModFlags) -> bool {
        if key.kind == KeyKind::Button {
            return self.button(key.code, down, 1);
        }
        let ok = if let Some(mac) = mac_from_key(key) {
            if is_flag_key(mac) {
                self.flag_key(key, mac, down, flags)
            } else {
                self.plain_key(mac, down, repeat, flags)
            }
        } else if let Some(code) = aux_code(key) {
            with_aux_cg_event(code, down, repeat, mods_to_cg(flags), |event| {
                // SAFETY: `event` is a live CGEventRef owned by the NSEvent for this closure.
                unsafe {
                    CGEventSetIntegerValueField(
                        event,
                        EventField::EVENT_SOURCE_USER_DATA,
                        SELF_TAG,
                    );
                    CGEventPost(POST_HID, event);
                }
            })
            .is_some()
        } else {
            false
        };
        if ok {
            if down {
                self.held.insert(key);
            } else {
                self.held.remove(&key);
            }
        }
        ok
    }

    fn plain_key(&self, mac: u16, down: bool, repeat: bool, flags: ModFlags) -> bool {
        let Ok(event) = CGEvent::new_keyboard_event(self.source.clone(), mac, down) else {
            return false;
        };
        event.set_flags(CGEventFlags::from_bits_retain(
            mods_to_cg(flags) | self.caps_state(),
        ));
        if repeat && down {
            event.set_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT, 1);
        }
        self.finish(&event)
    }

    /// Modifier / Fn / Caps Lock transition, posted as a `FlagsChanged` event.
    fn flag_key(&mut self, key: Key, mac: u16, down: bool, flags: ModFlags) -> bool {
        // The device bit of this very key follows the new state.
        if down {
            self.held.insert(key);
        } else {
            self.held.remove(&key);
        }
        let mut bits = mods_to_cg(flags) | self.held_device_bits();
        if mac == MAC_CAPS_LOCK && down {
            bits |= F_ALPHA_SHIFT;
        }
        let Ok(event) = CGEvent::new_keyboard_event(self.source.clone(), mac, down) else {
            return false;
        };
        event.set_type(CGEventType::FlagsChanged);
        event.set_flags(CGEventFlags::from_bits_retain(bits));
        self.finish(&event)
    }

    fn cursor(&self) -> Option<CGPoint> {
        CGEvent::new(self.source.clone()).ok().map(|e| e.location())
    }

    fn button(&mut self, number: u16, down: bool, click_state: i64) -> bool {
        let Some(location) = self.cursor() else {
            return false;
        };
        let (kind, button) = match (number, down) {
            (0, _) => return false,
            (1, true) => (CGEventType::LeftMouseDown, CGMouseButton::Left),
            (1, false) => (CGEventType::LeftMouseUp, CGMouseButton::Left),
            (2, true) => (CGEventType::RightMouseDown, CGMouseButton::Right),
            (2, false) => (CGEventType::RightMouseUp, CGMouseButton::Right),
            (_, true) => (CGEventType::OtherMouseDown, CGMouseButton::Center),
            (_, false) => (CGEventType::OtherMouseUp, CGMouseButton::Center),
        };
        let Ok(event) = CGEvent::new_mouse_event(self.source.clone(), kind, location, button)
        else {
            return false;
        };
        if number >= 3 {
            event.set_integer_value_field(
                EventField::MOUSE_EVENT_BUTTON_NUMBER,
                i64::from(number - 1),
            );
        }
        event.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, click_state);
        event.set_flags(CGEventFlags::from_bits_retain(self.caps_state()));
        let ok = self.finish(&event);
        let key = Key::button(number);
        if down {
            self.held.insert(key);
        } else {
            self.held.remove(&key);
        }
        ok
    }

    /// The pressed mouse button a move should drag, if any.
    fn dragging_button(&self) -> Option<u16> {
        for (number, hid_button) in [(1u16, 0u32), (2, 1), (3, 2)] {
            // SAFETY: plain query of the HID system state.
            let physical = unsafe { CGEventSourceButtonState(HID_SYSTEM_STATE, hid_button) };
            if physical || self.held.contains(&Key::button(number)) {
                return Some(number);
            }
        }
        self.held
            .iter()
            .filter(|k| k.kind == KeyKind::Button)
            .map(|k| k.code)
            .min()
    }

    fn pointer(&mut self, dx: i32, dy: i32, vertical: i32, horizontal: i32) -> bool {
        let mut ok = true;
        if dx != 0 || dy != 0 {
            ok &= self.move_by(dx, dy);
        }
        if vertical != 0 || horizontal != 0 {
            ok &= self.scroll(vertical, horizontal);
        }
        ok
    }

    fn move_by(&self, dx: i32, dy: i32) -> bool {
        let Some(at) = self.cursor() else {
            return false;
        };
        let location = CGPoint::new(at.x + f64::from(dx), at.y + f64::from(dy));
        let (kind, button, number) = match self.dragging_button() {
            None => (CGEventType::MouseMoved, CGMouseButton::Left, 0),
            Some(1) => (CGEventType::LeftMouseDragged, CGMouseButton::Left, 1),
            Some(2) => (CGEventType::RightMouseDragged, CGMouseButton::Right, 2),
            Some(n) => (CGEventType::OtherMouseDragged, CGMouseButton::Center, n),
        };
        let Ok(event) = CGEvent::new_mouse_event(self.source.clone(), kind, location, button)
        else {
            return false;
        };
        if number >= 3 {
            event.set_integer_value_field(
                EventField::MOUSE_EVENT_BUTTON_NUMBER,
                i64::from(number - 1),
            );
        }
        event.set_integer_value_field(EventField::MOUSE_EVENT_DELTA_X, i64::from(dx));
        event.set_integer_value_field(EventField::MOUSE_EVENT_DELTA_Y, i64::from(dy));
        self.finish(&event)
    }

    fn scroll(&self, vertical: i32, horizontal: i32) -> bool {
        // SAFETY: `source` is a live CGEventSource; the returned event (if any) is owned by us.
        let raw = unsafe {
            CGEventCreateScrollWheelEvent2(
                self.source.as_ptr() as *mut c_void,
                1, // kCGScrollEventUnitLine
                2,
                vertical,
                horizontal,
                0,
            )
        };
        if raw.is_null() {
            return false;
        }
        // SAFETY: `raw` is a +1 CGEventRef from a Create function.
        let event = unsafe { CGEvent::from_ptr(raw as *mut _) };
        self.finish(&event)
    }

    fn set_cursor(&self, x: f64, y: f64, screen: Option<u32>) -> bool {
        let mut point = CGPoint::new(x, y);
        if let Some(index) = screen {
            let Ok(displays) = CGDisplay::active_displays() else {
                return false;
            };
            let Some(id) = displays.get(index as usize) else {
                return false;
            };
            let origin = CGDisplay::new(*id).bounds().origin;
            point = CGPoint::new(origin.x + x, origin.y + y);
        }
        // SAFETY: plain call; without it the OS ignores mouse movement for 0.25 s after a warp.
        unsafe { CGSetLocalEventsSuppressionInterval(0.0) };
        CGDisplay::warp_mouse_cursor_position(point).is_ok()
            && CGDisplay::associate_mouse_and_mouse_cursor_position(true).is_ok()
    }

    fn double_click(&mut self, button: u16) -> bool {
        let mut ok = true;
        for click_state in [1, 2] {
            ok &= self.button(button, true, click_state);
            ok &= self.button(button, false, click_state);
        }
        ok
    }

    /// Release everything still held: plain keys, media keys and buttons first, modifiers last.
    fn release_all(&mut self) {
        let mut held: Vec<Key> = self.held.iter().copied().collect();
        held.sort_by_key(|k| k.modifier().is_some());
        for key in held {
            self.key(key, false, false, ModFlags::NONE);
        }
        self.held.clear();
    }
}

// ---- tap -------------------------------------------------------------------------------------

enum Verdict {
    Keep,
    Drop,
}

struct TapState {
    handler: RefCell<Box<dyn KeyHandler>>,
    poster: RefCell<Poster>,
    started: Instant,
    own_pid: i64,
    /// Virtual key codes of flag keys currently down, as observed from the OS.
    flag_keys_down: RefCell<HashSet<u16>>,
    port: Cell<*mut c_void>,
}

fn keyboard_type(raw: i64) -> Option<KeyboardType> {
    match raw {
        40 => Some(KeyboardType::Ansi),
        41 => Some(KeyboardType::Iso),
        42 => Some(KeyboardType::Jis),
        _ => None,
    }
}

impl TapState {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn is_own(&self, event: &CGEvent) -> bool {
        event.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA) == SELF_TAG
            || event.get_integer_value_field(EventField::EVENT_SOURCE_UNIX_PROCESS_ID)
                == self.own_pid
    }

    fn on_event(&self, kind: u32, raw: *mut c_void) -> Verdict {
        if kind == TAP_DISABLED_BY_TIMEOUT || kind == TAP_DISABLED_BY_USER_INPUT {
            let port = self.port.get();
            if !port.is_null() {
                // SAFETY: the port stays valid until the tap thread tears the tap down.
                unsafe { CGEventTapEnable(port, true) };
            }
            return Verdict::Keep;
        }
        // SAFETY: the tap hands us a valid CGEventRef it still owns; never release it.
        let event = ManuallyDrop::new(unsafe { CGEvent::from_ptr(raw as *mut _) });
        if self.is_own(&event) {
            return Verdict::Keep;
        }
        let time_ms = self.now_ms();
        let flags = event.get_flags().bits();
        let handled = match kind {
            EV_KEY_DOWN | EV_KEY_UP => {
                let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                let Some(key) = u16::try_from(code).ok().and_then(key_from_mac) else {
                    return Verdict::Keep;
                };
                let down = kind == EV_KEY_DOWN;
                let repeat = down
                    && event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0;
                let kb_type = keyboard_type(
                    event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYBOARD_TYPE),
                );
                self.input(key, down, repeat, kb_type, time_ms)
            }
            EV_FLAGS_CHANGED => {
                let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                let Some(code) = u16::try_from(code).ok() else {
                    return Verdict::Keep;
                };
                let was_down = self.flag_keys_down.borrow().contains(&code);
                let (Some(down), Some(key)) =
                    (flag_key_down(code, flags, was_down), key_from_mac(code))
                else {
                    return Verdict::Keep;
                };
                if down == was_down {
                    return Verdict::Keep;
                }
                if down {
                    self.flag_keys_down.borrow_mut().insert(code);
                } else {
                    self.flag_keys_down.borrow_mut().remove(&code);
                }
                let kb_type = keyboard_type(
                    event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYBOARD_TYPE),
                );
                self.input(key, down, false, kb_type, time_ms)
            }
            EV_LEFT_DOWN | EV_LEFT_UP | EV_RIGHT_DOWN | EV_RIGHT_UP | EV_OTHER_DOWN
            | EV_OTHER_UP => {
                let number = event.get_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER);
                let Some(number) = u16::try_from(number + 1).ok() else {
                    return Verdict::Keep;
                };
                let down = matches!(kind, EV_LEFT_DOWN | EV_RIGHT_DOWN | EV_OTHER_DOWN);
                self.input(Key::button(number), down, false, None, time_ms)
            }
            EV_MOUSE_MOVED | EV_LEFT_DRAGGED | EV_RIGHT_DRAGGED | EV_OTHER_DRAGGED => {
                let dx = event.get_integer_value_field(EventField::MOUSE_EVENT_DELTA_X);
                let dy = event.get_integer_value_field(EventField::MOUSE_EVENT_DELTA_Y);
                let clamp = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                self.handler
                    .borrow_mut()
                    .motion(clamp(dx), clamp(dy), time_ms)
            }
            EV_SYSTEM_DEFINED => {
                // SAFETY: `raw` is the valid CGEventRef of this callback.
                let Some(aux) = (unsafe { read_system_defined(raw) }) else {
                    return Verdict::Keep;
                };
                let Some(key) = aux_key(aux.code) else {
                    return Verdict::Keep;
                };
                self.input(key, aux.down, aux.repeat, None, time_ms)
            }
            _ => return Verdict::Keep,
        };
        self.poster.borrow_mut().run(&handled.actions);
        if !handled.pass {
            return Verdict::Drop;
        }
        let replaced = replace_mods(flags, handled.flags);
        if replaced != flags {
            event.set_flags(CGEventFlags::from_bits_retain(replaced));
        }
        Verdict::Keep
    }

    fn input(
        &self,
        key: Key,
        down: bool,
        repeat: bool,
        keyboard_type: Option<KeyboardType>,
        time_ms: u64,
    ) -> Handled {
        self.handler.borrow_mut().input(InputEvent {
            key,
            down,
            repeat,
            keyboard_type,
            time_ms,
        })
    }

    fn tick(&self) {
        let actions = self.handler.borrow_mut().tick(self.now_ms());
        if !actions.is_empty() {
            self.poster.borrow_mut().run(&actions);
        }
    }
}

unsafe extern "C" fn tap_callback(
    _proxy: *mut c_void,
    kind: u32,
    event: *mut c_void,
    user_info: *mut c_void,
) -> *mut c_void {
    // SAFETY: `user_info` is the `TapState` that outlives the tap (see `run_tap`).
    let state = unsafe { &*(user_info as *const TapState) };
    // A panic must not unwind through the C frames; let the event through instead.
    match catch_unwind(AssertUnwindSafe(|| state.on_event(kind, event))) {
        Ok(Verdict::Drop) => ptr::null_mut(),
        Ok(Verdict::Keep) | Err(_) => event,
    }
}

struct TapThread {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for TapThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub struct MacKeyboard;

impl KeyboardBackend for MacKeyboard {
    fn start(&self, handler: Box<dyn KeyHandler>) -> Result<KeyboardGuard, PlatformError> {
        if !unsafe { AXIsProcessTrusted() } {
            return Err(PlatformError::PermissionDenied("Accessibility"));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), PlatformError>>(1);
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("openwindow-keyboard-tap".into())
            .spawn(move || run_tap(handler, thread_stop, ready_tx))
            .map_err(|e| PlatformError::Backend(e.to_string()))?;
        let guard = TapThread {
            stop,
            thread: Some(thread),
        };
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(KeyboardGuard::new(guard)),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(PlatformError::Backend(
                "the keyboard thread exited before it started".into(),
            )),
        }
    }

    fn frontmost_app(&self) -> Result<Option<AppInfo>, PlatformError> {
        let front = run_tool("/usr/bin/lsappinfo", &["front"])?;
        let Some(asn) = parse_front_asn(&front) else {
            return Ok(None);
        };
        let info = run_tool(
            "/usr/bin/lsappinfo",
            &["info", "-only", "bundleid", "-only", "bundlepath", &asn],
        )?;
        Ok(parse_app_info(&info))
    }

    fn input_source(&self) -> Result<Option<InputSourceInfo>, PlatformError> {
        let layout = run_tool(
            "/usr/bin/defaults",
            &[
                "read",
                "com.apple.HIToolbox",
                "AppleCurrentKeyboardLayoutInputSourceID",
            ],
        )?;
        let selected = run_tool(
            "/usr/bin/defaults",
            &["read", "com.apple.HIToolbox", "AppleSelectedInputSources"],
        )?;
        Ok(parse_input_source(&layout, &selected))
    }
}

/// Run `program` with a fixed argv (no shell); an empty string when it exits non-zero.
fn run_tool(program: &str, args: &[&str]) -> Result<String, PlatformError> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| PlatformError::Backend(format!("cannot run {program}: {e}")))?;
    if !output.status.success() {
        return Ok(String::new());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run_tap(
    handler: Box<dyn KeyHandler>,
    stop: Arc<AtomicBool>,
    ready: mpsc::SyncSender<Result<(), PlatformError>>,
) {
    let Ok(poster) = Poster::new() else {
        let _ = ready.send(Err(PlatformError::Backend(
            "cannot create the event source".into(),
        )));
        return;
    };
    let state = Box::new(TapState {
        handler: RefCell::new(handler),
        poster: RefCell::new(poster),
        started: Instant::now(),
        own_pid: i64::from(std::process::id()),
        flag_keys_down: RefCell::new(HashSet::new()),
        port: Cell::new(ptr::null_mut()),
    });
    let mask = TAPPED_EVENTS.iter().fold(0u64, |m, t| m | (1 << t));
    // SAFETY: `state` outlives the tap: the tap is disabled and the port dropped before
    // `state` is dropped at the end of this function.
    let port = unsafe {
        CGEventTapCreate(
            TAP_SESSION,
            TAP_HEAD_INSERT,
            TAP_DEFAULT,
            mask,
            tap_callback,
            &*state as *const TapState as *mut c_void,
        )
    };
    if port.is_null() {
        let _ = ready.send(Err(PlatformError::PermissionDenied("Input Monitoring")));
        return;
    }
    // SAFETY: `CGEventTapCreate` returns a +1 mach port.
    let mach_port = unsafe { CFMachPort::wrap_under_create_rule(port as CFMachPortRef) };
    let Ok(source) = mach_port.create_runloop_source(0) else {
        let _ = ready.send(Err(PlatformError::Backend(
            "cannot create the event tap run-loop source".into(),
        )));
        return;
    };
    CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
    state.port.set(port);
    // SAFETY: `port` is the live tap port.
    unsafe { CGEventTapEnable(port, true) };
    let _ = ready.send(Ok(()));
    while !stop.load(Ordering::SeqCst) {
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, TICK, false);
        state.tick();
    }
    // Stop intercepting first, then release whatever is still held.
    // SAFETY: `port` is still alive (owned by `mach_port`).
    unsafe { CGEventTapEnable(port, false) };
    state.port.set(ptr::null_mut());
    CFRunLoop::get_current().remove_source(&source, unsafe { kCFRunLoopCommonModes });
    drop(source);
    drop(mach_port);
    state.poster.borrow_mut().release_all();
}

// ---- tool output parsing ---------------------------------------------------------------------

/// The `ASN:...` token printed by `lsappinfo front`.
fn parse_front_asn(output: &str) -> Option<String> {
    let token = output.split_whitespace().next()?;
    token.starts_with("ASN:").then(|| token.to_string())
}

/// `"Key"="value"` lines of `lsappinfo info`; `[ NULL ]` and empty values are absent.
fn parse_app_info(output: &str) -> Option<AppInfo> {
    let mut info = AppInfo::default();
    for line in output.lines() {
        let Some((key, value)) = split_assignment(line) else {
            continue;
        };
        if value.is_empty() || value.starts_with('[') {
            continue;
        }
        if key == "CFBundleIdentifier" {
            info.bundle_id = Some(value.to_string());
        } else if key.ends_with("BundlePath") {
            info.path = Some(value.to_string());
        }
    }
    (info.bundle_id.is_some() || info.path.is_some()).then_some(info)
}

/// `"key"="value"` / `key = "value";` -> (key, value) without quotes.
fn split_assignment(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once('=')?;
    let key = key.trim().trim_matches('"');
    let value = value
        .trim()
        .trim_end_matches(';')
        .trim()
        .trim_matches('"')
        .trim();
    Some((key, value))
}

/// Combine `AppleCurrentKeyboardLayoutInputSourceID` and `AppleSelectedInputSources`.
fn parse_input_source(layout_id: &str, selected: &str) -> Option<InputSourceInfo> {
    let id = Some(layout_id.trim().to_string()).filter(|s| !s.is_empty());
    let mode_id = selected.lines().find_map(|line| {
        let (key, value) = split_assignment(line)?;
        (key == "Input Mode" && !value.is_empty()).then(|| value.to_string())
    });
    if id.is_none() && mode_id.is_none() {
        return None;
    }
    let mut languages: Vec<String> = Vec::new();
    for source in [mode_id.as_deref(), id.as_deref()].into_iter().flatten() {
        if let Some(lang) = language_of(source) {
            if !languages.iter().any(|l| l == lang) {
                languages.push(lang.to_string());
            }
        }
    }
    Some(InputSourceInfo {
        id,
        mode_id,
        languages,
    })
}

/// Best-effort language of a well-known input source / mode id.
fn language_of(source: &str) -> Option<&'static str> {
    if source.contains(".SCIM") || source.contains("ChineseSimplified") {
        return Some("zh-Hans");
    }
    if source.contains(".TCIM") || source.contains("ChineseTraditional") {
        return Some("zh-Hant");
    }
    if source.contains("Kotoeri") || source.contains("Japanese") {
        return Some("ja");
    }
    if source.contains("Korean") {
        return Some("ko");
    }
    let layout = source.strip_prefix("com.apple.keylayout.")?;
    const LAYOUTS: &[(&str, &str)] = &[
        ("US", "en"),
        ("ABC", "en"),
        ("British", "en"),
        ("Australian", "en"),
        ("Canadian", "en"),
        ("Irish", "en"),
        ("Dvorak", "en"),
        ("Colemak", "en"),
        ("German", "de"),
        ("French", "fr"),
        ("Spanish", "es"),
        ("Italian", "it"),
        ("Russian", "ru"),
        ("Portuguese", "pt"),
        ("Brazilian", "pt"),
        ("Dutch", "nl"),
        ("Swedish", "sv"),
        ("Norwegian", "nb"),
        ("Danish", "da"),
        ("Finnish", "fi"),
        ("Polish", "pl"),
        ("Turkish", "tr"),
        ("Greek", "el"),
        ("Hebrew", "he"),
        ("Arabic", "ar"),
    ];
    LAYOUTS
        .iter()
        .find(|(prefix, _)| layout.starts_with(prefix))
        .map(|(_, lang)| *lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_table_is_injective_both_ways() {
        let mut macs = HashSet::new();
        let mut hids = HashSet::new();
        for (mac, hid) in KEY_TABLE {
            assert!(macs.insert(*mac), "duplicate mac code {mac:#x}");
            assert!(hids.insert(*hid), "duplicate hid usage {hid:#x}");
        }
        for (mac, hid) in KEY_TABLE {
            assert_eq!(key_from_mac(*mac), Some(Key::keyboard(*hid)));
            assert_eq!(mac_from_key(Key::keyboard(*hid)), Some(*mac));
        }
        assert_eq!(key_from_mac(MAC_FN), Some(FN_KEY));
        assert_eq!(mac_from_key(FN_KEY), Some(MAC_FN));
    }

    #[test]
    fn table_covers_letters_digits_f_keys_and_modifiers() {
        for hid in 0x04..=0x27u16 {
            assert!(mac_from_key(Key::keyboard(hid)).is_some(), "hid {hid:#x}");
        }
        for hid in 0x3A..=0x45u16 {
            assert!(mac_from_key(Key::keyboard(hid)).is_some(), "F-key {hid:#x}");
        }
        for hid in 0x68..=0x6Fu16 {
            assert!(
                mac_from_key(Key::keyboard(hid)).is_some(),
                "F13-F20 {hid:#x}"
            );
        }
        for (mac, hid) in [
            (0x3B, 0xE0),
            (0x38, 0xE1),
            (0x3A, 0xE2),
            (0x37, 0xE3),
            (0x3E, 0xE4),
            (0x3C, 0xE5),
            (0x3D, 0xE6),
            (0x36, 0xE7),
        ] {
            assert_eq!(key_from_mac(mac), Some(Key::keyboard(hid)));
        }
        assert_eq!(key_from_mac(0x00), Some(Key::keyboard(0x04))); // A
        assert_eq!(key_from_mac(0x0A), Some(Key::keyboard(0x64))); // ISO section
        assert_eq!(key_from_mac(0x7E), Some(Key::keyboard(0x52))); // Up
        assert_eq!(key_from_mac(0x34), None);
    }

    #[test]
    fn every_flag_key_maps_to_a_modifier() {
        for fk in &FLAG_KEYS {
            let key = key_from_mac(fk.mac).unwrap();
            assert!(key.modifier().is_some());
            assert!(is_flag_key(fk.mac));
        }
        assert_eq!(FN_KEY.modifier(), Some(ModFlags::FN));
        assert!(is_flag_key(MAC_CAPS_LOCK));
        assert!(!is_flag_key(0x00));
    }

    #[test]
    fn modifier_state_comes_from_device_bits() {
        // Left shift down, then right shift joins, then left shift releases.
        assert_eq!(flag_key_down(0x38, F_SHIFT | 0x2, false), Some(true));
        assert_eq!(flag_key_down(0x3C, F_SHIFT | 0x2 | 0x4, false), Some(true));
        assert_eq!(flag_key_down(0x38, F_SHIFT | 0x4, true), Some(false));
        assert_eq!(flag_key_down(0x3C, 0, true), Some(false));
        // Right control (0x2000) is distinct from left control (0x1).
        assert_eq!(flag_key_down(0x3E, F_CONTROL | 0x2000, false), Some(true));
        assert_eq!(flag_key_down(0x3B, F_CONTROL | 0x2000, true), Some(false));
    }

    #[test]
    fn modifier_without_device_bits_toggles() {
        assert_eq!(flag_key_down(0x37, F_COMMAND, false), Some(true));
        assert_eq!(flag_key_down(0x37, F_COMMAND, true), Some(false));
        assert_eq!(flag_key_down(0x37, 0, true), Some(false));
    }

    #[test]
    fn fn_and_caps_follow_their_flags() {
        assert_eq!(flag_key_down(MAC_FN, F_SECONDARY_FN, false), Some(true));
        assert_eq!(flag_key_down(MAC_FN, 0, true), Some(false));
        assert_eq!(
            flag_key_down(MAC_CAPS_LOCK, F_ALPHA_SHIFT, false),
            Some(true)
        );
        assert_eq!(flag_key_down(MAC_CAPS_LOCK, 0, true), Some(false));
        assert_eq!(flag_key_down(0x00, F_SHIFT, false), None);
    }

    #[test]
    fn mod_flags_round_trip_and_keep_unrelated_bits() {
        let all = ModFlags::CONTROL
            .with(ModFlags::SHIFT)
            .with(ModFlags::OPTION)
            .with(ModFlags::COMMAND)
            .with(ModFlags::FN);
        assert_eq!(cg_to_mods(mods_to_cg(all)), all);
        assert_eq!(cg_to_mods(mods_to_cg(ModFlags::NONE)), ModFlags::NONE);
        assert_eq!(
            mods_to_cg(ModFlags::COMMAND),
            CGEventFlags::CGEventFlagCommand.bits()
        );
        assert_eq!(
            mods_to_cg(ModFlags::FN),
            CGEventFlags::CGEventFlagSecondaryFn.bits()
        );

        let numpad = CGEventFlags::CGEventFlagNumericPad.bits();
        let orig = F_ALPHA_SHIFT | numpad | F_SHIFT | F_COMMAND | 0x2 | 0x8;
        let replaced = replace_mods(orig, ModFlags::OPTION);
        assert_eq!(replaced, F_ALPHA_SHIFT | numpad | F_ALTERNATE | 0x2 | 0x8);
        assert_eq!(replace_mods(orig, cg_to_mods(orig)), orig);
    }

    #[test]
    fn aux_table_is_injective_and_round_trips() {
        let mut codes = HashSet::new();
        let mut keys = HashSet::new();
        for (code, kind, usage) in AUX_KEYS {
            assert!(codes.insert(*code));
            assert!(keys.insert((*kind, *usage)));
            let key = aux_key(*code).unwrap();
            assert_eq!(aux_code(key), Some(*code));
        }
        assert_eq!(
            aux_key(0),
            Some(Key {
                kind: KeyKind::Consumer,
                code: 0xE9
            })
        );
        assert_eq!(
            aux_key(16),
            Some(Key {
                kind: KeyKind::Consumer,
                code: 0xCD
            })
        );
        assert_eq!(aux_key(99), None);
    }

    #[test]
    fn aux_data1_decodes() {
        assert_eq!(
            decode_aux(encode_aux(16, true, false)),
            Some(AuxEvent {
                code: 16,
                down: true,
                repeat: false
            })
        );
        assert_eq!(
            decode_aux(encode_aux(0, true, true)),
            Some(AuxEvent {
                code: 0,
                down: true,
                repeat: true
            })
        );
        assert_eq!(
            decode_aux(encode_aux(7, false, false)),
            Some(AuxEvent {
                code: 7,
                down: false,
                repeat: false
            })
        );
        assert_eq!(decode_aux(0x0010_0000), None);
    }

    #[test]
    fn aux_event_survives_an_nsevent_round_trip() {
        // Builds NSEvent / CGEvent objects only; nothing is posted.
        for (code, down, repeat) in [(0u8, true, false), (16, false, false), (23, true, true)] {
            let decoded = with_aux_cg_event(code, down, repeat, 0, |cg| {
                // SAFETY: `cg` is valid inside the closure.
                unsafe { read_system_defined(cg as *mut c_void) }
            })
            .expect("NSEvent system-defined event");
            assert_eq!(decoded, Some(AuxEvent { code, down, repeat }));
        }
    }

    #[test]
    fn keyboard_types() {
        assert_eq!(keyboard_type(40), Some(KeyboardType::Ansi));
        assert_eq!(keyboard_type(41), Some(KeyboardType::Iso));
        assert_eq!(keyboard_type(42), Some(KeyboardType::Jis));
        assert_eq!(keyboard_type(59), None);
    }

    #[test]
    fn parses_lsappinfo_front() {
        assert_eq!(
            parse_front_asn("ASN:0x0-0x2b02b:\n").as_deref(),
            Some("ASN:0x0-0x2b02b:")
        );
        assert_eq!(parse_front_asn(""), None);
        assert_eq!(parse_front_asn("garbage\n"), None);
    }

    #[test]
    fn parses_lsappinfo_info() {
        let out = "\"CFBundleIdentifier\"=\"dev.herdr.app\" \n\"LSBundlePath\"=\"/Users/me/Applications/Herdr.app\"\n";
        assert_eq!(
            parse_app_info(out),
            Some(AppInfo {
                bundle_id: Some("dev.herdr.app".into()),
                path: Some("/Users/me/Applications/Herdr.app".into()),
            })
        );
        let partial = "\"CFBundleIdentifier\"=[ NULL ]\n\"LSBundlePath\"=\"/Applications/X.app\"\n";
        assert_eq!(
            parse_app_info(partial),
            Some(AppInfo {
                bundle_id: None,
                path: Some("/Applications/X.app".into()),
            })
        );
        assert_eq!(parse_app_info(""), None);
        assert_eq!(parse_app_info("\"CFBundleIdentifier\"=[ NULL ]\n"), None);
    }

    #[test]
    fn parses_input_source() {
        let selected = "(\n        {\n        \"Bundle ID\" = \"com.apple.PressAndHold\";\n        InputSourceKind = \"Non Keyboard Input Method\";\n    },\n        {\n        InputSourceKind = \"Keyboard Layout\";\n        \"KeyboardLayout ID\" = 252;\n        \"KeyboardLayout Name\" = ABC;\n    }\n)\n";
        assert_eq!(
            parse_input_source("com.apple.keylayout.ABC\n", selected),
            Some(InputSourceInfo {
                id: Some("com.apple.keylayout.ABC".into()),
                mode_id: None,
                languages: vec!["en".into()],
            })
        );
        let ime = "(\n    {\n        \"Bundle ID\" = \"com.apple.inputmethod.SCIM\";\n        \"Input Mode\" = \"com.apple.inputmethod.SCIM.ITABC\";\n        InputSourceKind = \"Input Mode\";\n    }\n)\n";
        let parsed = parse_input_source("com.apple.keylayout.US\n", ime).unwrap();
        assert_eq!(
            parsed.mode_id.as_deref(),
            Some("com.apple.inputmethod.SCIM.ITABC")
        );
        assert_eq!(
            parsed.languages,
            vec!["zh-Hans".to_string(), "en".to_string()]
        );
        assert_eq!(parse_input_source("", ""), None);
    }
}
