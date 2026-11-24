//! `karabiner.json` key names <-> [`Key`], and the modifier names used by `from.modifiers`,
//! `to.modifiers` and conditions.

use crate::keys_table::NAMES;
use openwindow_platform::{Key, KeyKind};

/// The JSON field a key is written under; each field has its own name table (`power` is both a
/// `key_code` and a `consumer_key_code`).
pub const KEY_FIELDS: &[(&str, KeyKind)] = &[
    ("key_code", KeyKind::Keyboard),
    ("consumer_key_code", KeyKind::Consumer),
    ("apple_vendor_keyboard_key_code", KeyKind::AppleKeyboard),
    ("apple_vendor_top_case_key_code", KeyKind::AppleTopCase),
    ("pointing_button", KeyKind::Button),
];

pub const MAX_BUTTON: u16 = 32;

pub fn field_kind(field: &str) -> Option<KeyKind> {
    KEY_FIELDS
        .iter()
        .find(|(f, _)| *f == field)
        .map(|(_, k)| *k)
}

pub fn field_of(kind: KeyKind) -> &'static str {
    KEY_FIELDS
        .iter()
        .find(|(_, k)| *k == kind)
        .map_or("key_code", |(f, _)| f)
}

/// `None` for an unknown name. `vk_none` resolves to usage 0 (a key that produces nothing).
pub fn parse_key(kind: KeyKind, name: &str) -> Option<Key> {
    if kind == KeyKind::Button {
        let n: u16 = name.strip_prefix("button")?.parse().ok()?;
        return (1..=MAX_BUTTON).contains(&n).then(|| Key::button(n));
    }
    if kind == KeyKind::Keyboard && name == "fn" {
        return Some(Key {
            kind: KeyKind::AppleTopCase,
            code: 0x03,
        });
    }
    NAMES
        .iter()
        .find(|(n, k, _)| *k == kind && *n == name)
        .map(|(_, k, code)| Key {
            kind: *k,
            code: *code,
        })
}

/// The canonical name (first table entry) of a key.
pub fn key_name(key: Key) -> String {
    if key.kind == KeyKind::Button {
        return format!("button{}", key.code);
    }
    NAMES
        .iter()
        .find(|(_, k, code)| *k == key.kind && *code == key.code)
        .map_or_else(
            || format!("{}:{:#06x}", field_of(key.kind), key.code),
            |(n, _, _)| (*n).to_string(),
        )
}

/// Every key name of one kind, for editors and autocompletion.
pub fn names_of(kind: KeyKind) -> Vec<String> {
    if kind == KeyKind::Button {
        return (1..=MAX_BUTTON).map(|n| format!("button{n}")).collect();
    }
    NAMES
        .iter()
        .filter(|(_, k, _)| *k == kind)
        .map(|(n, _, _)| (*n).to_string())
        .collect()
}

/// A modifier as written in `modifiers` lists: a side-specific key, either side of a
/// family, `caps_lock`, `fn` or `any`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModName {
    Command,
    Control,
    Option,
    Shift,
    LeftCommand,
    LeftControl,
    LeftOption,
    LeftShift,
    RightCommand,
    RightControl,
    RightOption,
    RightShift,
    CapsLock,
    Fn,
    Any,
}

const LEFT_CONTROL: u16 = 0xE0;
const LEFT_SHIFT: u16 = 0xE1;
const LEFT_OPTION: u16 = 0xE2;
const LEFT_COMMAND: u16 = 0xE3;
const RIGHT_CONTROL: u16 = 0xE4;
const RIGHT_SHIFT: u16 = 0xE5;
const RIGHT_OPTION: u16 = 0xE6;
const RIGHT_COMMAND: u16 = 0xE7;
const CAPS_LOCK: u16 = 0x39;

const LEFT_CONTROL_KEY: Key = Key::keyboard(LEFT_CONTROL);
const LEFT_SHIFT_KEY: Key = Key::keyboard(LEFT_SHIFT);
const LEFT_OPTION_KEY: Key = Key::keyboard(LEFT_OPTION);
const LEFT_COMMAND_KEY: Key = Key::keyboard(LEFT_COMMAND);
const RIGHT_CONTROL_KEY: Key = Key::keyboard(RIGHT_CONTROL);
const RIGHT_SHIFT_KEY: Key = Key::keyboard(RIGHT_SHIFT);
const RIGHT_OPTION_KEY: Key = Key::keyboard(RIGHT_OPTION);
const RIGHT_COMMAND_KEY: Key = Key::keyboard(RIGHT_COMMAND);
const CAPS_LOCK_KEY: Key = Key::keyboard(CAPS_LOCK);
const FN_KEY: Key = Key {
    kind: KeyKind::AppleTopCase,
    code: 0x03,
};

impl ModName {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "command" => Self::Command,
            "control" => Self::Control,
            "option" => Self::Option,
            "shift" => Self::Shift,
            "left_command" => Self::LeftCommand,
            "left_control" => Self::LeftControl,
            "left_option" => Self::LeftOption,
            "left_shift" => Self::LeftShift,
            "right_command" => Self::RightCommand,
            "right_control" => Self::RightControl,
            "right_option" => Self::RightOption,
            "right_shift" => Self::RightShift,
            "caps_lock" => Self::CapsLock,
            "fn" => Self::Fn,
            "any" => Self::Any,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Control => "control",
            Self::Option => "option",
            Self::Shift => "shift",
            Self::LeftCommand => "left_command",
            Self::LeftControl => "left_control",
            Self::LeftOption => "left_option",
            Self::LeftShift => "left_shift",
            Self::RightCommand => "right_command",
            Self::RightControl => "right_control",
            Self::RightOption => "right_option",
            Self::RightShift => "right_shift",
            Self::CapsLock => "caps_lock",
            Self::Fn => "fn",
            Self::Any => "any",
        }
    }

    /// The physical keys that satisfy this modifier (empty for `any`).
    pub fn keys(self) -> &'static [Key] {
        match self {
            Self::Command => &[LEFT_COMMAND_KEY, RIGHT_COMMAND_KEY],
            Self::Control => &[LEFT_CONTROL_KEY, RIGHT_CONTROL_KEY],
            Self::Option => &[LEFT_OPTION_KEY, RIGHT_OPTION_KEY],
            Self::Shift => &[LEFT_SHIFT_KEY, RIGHT_SHIFT_KEY],
            Self::LeftCommand => &[LEFT_COMMAND_KEY],
            Self::LeftControl => &[LEFT_CONTROL_KEY],
            Self::LeftOption => &[LEFT_OPTION_KEY],
            Self::LeftShift => &[LEFT_SHIFT_KEY],
            Self::RightCommand => &[RIGHT_COMMAND_KEY],
            Self::RightControl => &[RIGHT_CONTROL_KEY],
            Self::RightOption => &[RIGHT_OPTION_KEY],
            Self::RightShift => &[RIGHT_SHIFT_KEY],
            Self::CapsLock => &[CAPS_LOCK_KEY],
            Self::Fn => &[FN_KEY],
            Self::Any => &[],
        }
    }

    /// The key pressed to produce this modifier (the left one for a family name).
    pub fn key(self) -> Option<Key> {
        self.keys().first().copied()
    }
}

/// Whether `key` is a key the output side tracks as a held modifier (the eight modifier keys,
/// Fn and Caps Lock).
pub fn is_modifier_key(key: Key) -> bool {
    key.modifier().is_some() || key == Key::keyboard(CAPS_LOCK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_resolve_per_field() {
        assert_eq!(
            parse_key(KeyKind::Keyboard, "left_command"),
            Some(Key::keyboard(0xE3))
        );
        assert_eq!(
            parse_key(KeyKind::Consumer, "volume_increment"),
            Some(Key {
                kind: KeyKind::Consumer,
                code: 0xE9
            })
        );
        assert_eq!(parse_key(KeyKind::Button, "button2"), Some(Key::button(2)));
        assert_eq!(parse_key(KeyKind::Button, "button0"), None);
        assert_eq!(parse_key(KeyKind::Keyboard, "nope"), None);
    }

    #[test]
    fn canonical_names_round_trip() {
        for name in ["a", "caps_lock", "left_option", "f13", "return_or_enter"] {
            let key = parse_key(KeyKind::Keyboard, name).unwrap();
            assert_eq!(key_name(key), name);
        }
    }

    #[test]
    fn fn_is_the_apple_top_case_key() {
        let fn_key = parse_key(KeyKind::Keyboard, "fn").unwrap();
        assert_eq!(fn_key.modifier(), Some(openwindow_platform::ModFlags::FN));
    }

    #[test]
    fn modifier_families_cover_both_sides() {
        assert_eq!(ModName::parse("shift").unwrap().keys().len(), 2);
        assert_eq!(ModName::parse("left_shift").unwrap().keys().len(), 1);
        assert!(ModName::parse("any").unwrap().keys().is_empty());
    }
}
