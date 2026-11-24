//! Pure helpers around modifier flags, key strokes, HID aux keys and mouse button numbers.

use crate::model::{Button, ModKey};
use core_graphics::event::{CGEventFlags, CGEventType, CGMouseButton};
use openwindow_platform::{macos_key_code, Chord};

pub const SHIFT: u64 = CGEventFlags::CGEventFlagShift.bits();
pub const CONTROL: u64 = CGEventFlags::CGEventFlagControl.bits();
pub const ALT: u64 = CGEventFlags::CGEventFlagAlternate.bits();
pub const COMMAND: u64 = CGEventFlags::CGEventFlagCommand.bits();
/// Set on real arrow/function key events; the system shortcuts for F11 and the Launchpad key
/// are registered with it.
pub const SECONDARY_FN: u64 = CGEventFlags::CGEventFlagSecondaryFn.bits();
pub const MODIFIER_MASK: u64 = SHIFT | CONTROL | ALT | COMMAND;

/// Virtual key code of the Fn/Globe key.
pub const KEY_FN: u16 = 0x3F;

pub fn flag_bits(key: ModKey) -> u64 {
    match key {
        ModKey::Shift => SHIFT,
        ModKey::Control => CONTROL,
        ModKey::Alt => ALT,
        ModKey::Command => COMMAND,
    }
}

/// The keyboard modifiers set in `flags`, in `Shift, Control, Alt, Command` order.
pub fn modifiers_from_flags(flags: u64) -> Vec<ModKey> {
    [ModKey::Shift, ModKey::Control, ModKey::Alt, ModKey::Command]
        .into_iter()
        .filter(|m| flags & flag_bits(*m) != 0)
        .collect()
}

/// A key press: virtual key code plus the modifier flags to post with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyStroke {
    pub code: u16,
    pub flags: u64,
}

impl KeyStroke {
    pub const fn new(code: u16, flags: u64) -> Self {
        Self { code, flags }
    }
}

/// Parses `cmd+shift+4`-style text into a key code and flags.
pub fn parse_shortcut(text: &str) -> Result<KeyStroke, String> {
    let chord = Chord::parse(text).map_err(|e| e.to_string())?;
    let code = macos_key_code(&chord.key)
        .ok_or_else(|| format!("key `{}` does not exist on macOS", chord.key))?;
    let mut flags = 0;
    for (on, bit) in [
        (chord.shift, SHIFT),
        (chord.ctrl, CONTROL),
        (chord.alt, ALT),
        (chord.super_key, COMMAND),
    ] {
        if on {
            flags |= bit;
        }
    }
    Ok(KeyStroke { code, flags })
}

/// `NX_KEYTYPE_*` codes of the HID auxiliary (media) keys.
pub mod aux {
    pub const SOUND_UP: u32 = 0;
    pub const SOUND_DOWN: u32 = 1;
    pub const BRIGHTNESS_UP: u32 = 2;
    pub const BRIGHTNESS_DOWN: u32 = 3;
    pub const MUTE: u32 = 7;
    pub const PLAY: u32 = 16;
    pub const NEXT: u32 = 17;
    pub const PREVIOUS: u32 = 18;
}

/// `NSEvent` modifier-flag word of an aux key event (`0xa00` down, `0xb00` up).
pub fn aux_modifier_flags(down: bool) -> usize {
    if down {
        0xa00
    } else {
        0xb00
    }
}

/// `data1` of an `NSSystemDefined` subtype-8 event: key code in the high word, key state in
/// bits 8..16 (`0xa` down, `0xb` up), repeat flag clear.
pub fn aux_data1(key: u32, down: bool) -> isize {
    let state: u32 = if down { 0xa } else { 0xb };
    ((key << 16) | (state << 8)) as isize
}

/// Event types and `CGMouseButton` used to synthesize `button` (CG numbering).
#[derive(Debug, Clone, Copy)]
pub struct ButtonKind {
    pub down: CGEventType,
    pub up: CGEventType,
    pub cg_button: CGMouseButton,
}

pub fn button_kind(button: Button) -> ButtonKind {
    match button {
        0 => ButtonKind {
            down: CGEventType::LeftMouseDown,
            up: CGEventType::LeftMouseUp,
            cg_button: CGMouseButton::Left,
        },
        1 => ButtonKind {
            down: CGEventType::RightMouseDown,
            up: CGEventType::RightMouseUp,
            cg_button: CGMouseButton::Right,
        },
        _ => ButtonKind {
            down: CGEventType::OtherMouseDown,
            up: CGEventType::OtherMouseUp,
            cg_button: CGMouseButton::Center,
        },
    }
}

/// Button number and press state of a mouse button event type; `other` is the value of the
/// button-number field, used for the `Other*` types only.
pub fn button_of_event(kind: CGEventType, other: i64) -> Option<(Button, bool)> {
    let other = Button::try_from(other).unwrap_or(2);
    match kind {
        CGEventType::LeftMouseDown => Some((0, true)),
        CGEventType::LeftMouseUp => Some((0, false)),
        CGEventType::RightMouseDown => Some((1, true)),
        CGEventType::RightMouseUp => Some((1, false)),
        CGEventType::OtherMouseDown => Some((other, true)),
        CGEventType::OtherMouseUp => Some((other, false)),
        _ => None,
    }
}

/// Button number of a dragged event type.
pub fn button_of_drag(kind: CGEventType, other: i64) -> Option<Button> {
    match kind {
        CGEventType::LeftMouseDragged => Some(0),
        CGEventType::RightMouseDragged => Some(1),
        CGEventType::OtherMouseDragged => Some(Button::try_from(other).unwrap_or(2)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_are_extracted_in_fixed_order() {
        let flags = COMMAND | SHIFT | 0x0001_0000 | SECONDARY_FN;
        assert_eq!(
            modifiers_from_flags(flags),
            vec![ModKey::Shift, ModKey::Command]
        );
        assert!(modifiers_from_flags(0).is_empty());
    }

    #[test]
    fn flag_bits_round_trip() {
        for key in [ModKey::Shift, ModKey::Control, ModKey::Alt, ModKey::Command] {
            assert_eq!(modifiers_from_flags(flag_bits(key)), vec![key]);
        }
    }

    #[test]
    fn shortcut_maps_to_key_code_and_flags() {
        let stroke = parse_shortcut("cmd+shift+4").expect("valid chord");
        assert_eq!(stroke, KeyStroke::new(0x15, COMMAND | SHIFT));
        let stroke = parse_shortcut("ctrl+left").expect("valid chord");
        assert_eq!(stroke, KeyStroke::new(0x7B, CONTROL));
    }

    #[test]
    fn bad_shortcuts_are_errors() {
        assert!(parse_shortcut("").is_err());
        assert!(parse_shortcut("cmd+").is_err());
        assert!(parse_shortcut("f21").is_err());
    }

    #[test]
    fn aux_events_encode_key_and_state() {
        assert_eq!(aux_data1(aux::SOUND_UP, true), 0x000A00);
        assert_eq!(aux_data1(aux::SOUND_UP, false), 0x000B00);
        assert_eq!(aux_data1(aux::PLAY, true), 0x10_0A00);
        assert_eq!(aux_data1(aux::MUTE, false), 0x07_0B00);
        assert_eq!(aux_modifier_flags(true), 0xa00);
        assert_eq!(aux_modifier_flags(false), 0xb00);
    }

    #[test]
    fn buttons_map_to_event_types() {
        assert!(matches!(button_kind(0).down, CGEventType::LeftMouseDown));
        assert!(matches!(button_kind(1).up, CGEventType::RightMouseUp));
        assert!(matches!(button_kind(7).down, CGEventType::OtherMouseDown));
        assert_eq!(
            button_of_event(CGEventType::OtherMouseDown, 4),
            Some((4, true))
        );
        assert_eq!(
            button_of_event(CGEventType::RightMouseUp, 0),
            Some((1, false))
        );
        assert_eq!(button_of_event(CGEventType::ScrollWheel, 0), None);
        assert_eq!(button_of_drag(CGEventType::OtherMouseDragged, 3), Some(3));
        assert_eq!(button_of_drag(CGEventType::MouseMoved, 3), None);
    }
}
