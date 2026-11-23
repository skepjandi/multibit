//! Key tables for X11 global hotkeys: chord key names -> keysyms, modifier masks, and the
//! keysym -> keycode lookup over a `GetKeyboardMapping` reply.

use crate::Chord;

pub(super) mod modmask {
    pub const SHIFT: u16 = 1 << 0;
    pub const LOCK: u16 = 1 << 1;
    pub const CONTROL: u16 = 1 << 2;
    pub const MOD1: u16 = 1 << 3;
    /// NumLock on every mainstream keymap.
    pub const MOD2: u16 = 1 << 4;
    pub const MOD4: u16 = 1 << 6;
}

/// X11 keysym for a normalized chord key name (see `Chord::key`).
pub(super) fn keysym_for_key(name: &str) -> Option<u32> {
    let bytes = name.as_bytes();
    if bytes.len() == 1 && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return Some(u32::from(bytes[0])); // Latin-1 keysyms equal their ASCII code
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then(|| 0xffbe + n - 1);
    }
    Some(match name {
        "left" => 0xff51,
        "up" => 0xff52,
        "right" => 0xff53,
        "down" => 0xff54,
        "space" => 0x20,
        "return" => 0xff0d,
        "tab" => 0xff09,
        "escape" => 0xff1b,
        "backspace" => 0xff08,
        "comma" => 0x2c,
        "period" => 0x2e,
        "minus" => 0x2d,
        "equal" => 0x3d,
        "slash" => 0x2f,
        "backslash" => 0x5c,
        "semicolon" => 0x3b,
        "quote" => 0x27,
        "grave" => 0x60,
        "lbracket" => 0x5b,
        "rbracket" => 0x5d,
        _ => return None,
    })
}

/// Modifier mask of the chord's modifiers (Super is Mod4, Alt is Mod1).
pub(super) fn modifiers_for(chord: &Chord) -> u16 {
    let mut mask = 0;
    if chord.shift {
        mask |= modmask::SHIFT;
    }
    if chord.ctrl {
        mask |= modmask::CONTROL;
    }
    if chord.alt {
        mask |= modmask::MOD1;
    }
    if chord.super_key {
        mask |= modmask::MOD4;
    }
    mask
}

/// Every CapsLock/NumLock combination; a grab must be installed for each, otherwise the
/// hotkey stops working while a lock is on.
pub(super) const LOCK_VARIANTS: [u16; 4] = [
    0,
    modmask::LOCK,
    modmask::MOD2,
    modmask::LOCK | modmask::MOD2,
];

/// Event `state` reduced to the modifiers a chord can name (locks removed).
pub(super) fn normalize_state(state: u16) -> u16 {
    state & (modmask::SHIFT | modmask::CONTROL | modmask::MOD1 | modmask::MOD4)
}

/// First keycode whose unshifted/shifted column of the first group produces `keysym`.
/// `keysyms` is the flat `GetKeyboardMapping` reply for keycodes starting at `min_keycode`.
pub(super) fn keycode_for_keysym(
    keysyms: &[u32],
    per_keycode: usize,
    min_keycode: u8,
    keysym: u32,
) -> Option<u8> {
    if per_keycode == 0 {
        return None;
    }
    for column in 0..per_keycode.min(2) {
        for (index, row) in keysyms.chunks(per_keycode).enumerate() {
            if row.get(column) == Some(&keysym) {
                return u8::try_from(index + usize::from(min_keycode)).ok();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysym_table() {
        assert_eq!(keysym_for_key("h"), Some(0x68));
        assert_eq!(keysym_for_key("1"), Some(0x31));
        assert_eq!(keysym_for_key("f1"), Some(0xffbe));
        assert_eq!(keysym_for_key("f12"), Some(0xffc9));
        assert_eq!(keysym_for_key("f24"), Some(0xffd5));
        assert_eq!(keysym_for_key("left"), Some(0xff51));
        assert_eq!(keysym_for_key("return"), Some(0xff0d));
        assert_eq!(keysym_for_key("grave"), Some(0x60));
        assert_eq!(keysym_for_key("nope"), None);
        assert_eq!(keysym_for_key("f25"), None);
    }

    #[test]
    fn every_parseable_chord_key_has_a_keysym() {
        for key in [
            "a",
            "z",
            "0",
            "9",
            "f1",
            "f24",
            "left",
            "right",
            "up",
            "down",
            "space",
            "return",
            "tab",
            "escape",
            "backspace",
            "comma",
            "period",
            "minus",
            "equal",
            "slash",
            "backslash",
            "semicolon",
            "quote",
            "grave",
            "lbracket",
            "rbracket",
        ] {
            let chord = Chord::parse(&format!("alt+{key}")).unwrap();
            assert!(keysym_for_key(&chord.key).is_some(), "{key}");
        }
    }

    #[test]
    fn modifier_masks() {
        let chord = Chord::parse("ctrl+alt+shift+super+h").unwrap();
        assert_eq!(modifiers_for(&chord), 1 | 4 | 8 | 64);
        let chord = Chord::parse("alt+h").unwrap();
        assert_eq!(modifiers_for(&chord), modmask::MOD1);
    }

    #[test]
    fn lock_bits_are_stripped_from_event_state() {
        let state = modmask::MOD4 | modmask::LOCK | modmask::MOD2;
        assert_eq!(normalize_state(state), modmask::MOD4);
        assert_eq!(LOCK_VARIANTS.len(), 4);
    }

    #[test]
    fn keycode_lookup_uses_first_group_columns() {
        // keycodes 8.. ; 2 columns per keycode
        let map = [
            0x61, 0x41, // 8: a / A
            0x31, 0x21, // 9: 1 / !
            0x21, 0x31, // 10: ! / 1 (shifted column match only for second pass)
        ];
        assert_eq!(keycode_for_keysym(&map, 2, 8, 0x61), Some(8));
        assert_eq!(keycode_for_keysym(&map, 2, 8, 0x31), Some(9));
        assert_eq!(keycode_for_keysym(&map, 2, 8, 0x41), Some(8));
        assert_eq!(keycode_for_keysym(&map, 2, 8, 0x7a), None);
        assert_eq!(keycode_for_keysym(&map, 0, 8, 0x61), None);
    }
}
