//! Parsing of hotkey chords such as `alt+shift+h` or `super+1`, shared by every OS backend.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    pub ctrl: bool,
    /// Option on macOS.
    pub alt: bool,
    pub shift: bool,
    /// Command on macOS, Windows key on Windows, Super on Linux.
    pub super_key: bool,
    /// Normalized lowercase key name: `a`..`z`, `0`..`9`, `f1`..`f24`, `left`, `right`, `up`,
    /// `down`, `space`, `return`, `tab`, `escape`, `backspace`, `comma`, `period`, `minus`,
    /// `equal`, `slash`, `backslash`, `semicolon`, `quote`, `grave`, `lbracket`, `rbracket`.
    pub key: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ChordError {
    #[error("empty chord")]
    Empty,
    #[error("chord `{0}` has no key (modifiers only)")]
    NoKey(String),
    #[error("chord `{0}` has more than one non-modifier key")]
    MultipleKeys(String),
    #[error("unknown key `{0}`")]
    UnknownKey(String),
}

const NAMED_KEYS: &[&str] = &[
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
];

fn normalize_key(raw: &str) -> Option<String> {
    let k = raw.to_ascii_lowercase();
    let k = match k.as_str() {
        "enter" => "return",
        "esc" => "escape",
        "," => "comma",
        "." => "period",
        "-" => "minus",
        "=" => "equal",
        "/" => "slash",
        "\\" => "backslash",
        ";" => "semicolon",
        "'" => "quote",
        "`" => "grave",
        "[" => "lbracket",
        "]" => "rbracket",
        other => other,
    }
    .to_string();
    let single = k.len() == 1
        && k.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let function = k
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n));
    (single || function || NAMED_KEYS.contains(&k.as_str())).then_some(k)
}

impl Chord {
    pub fn parse(text: &str) -> Result<Chord, ChordError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(ChordError::Empty);
        }
        let mut chord = Chord {
            ctrl: false,
            alt: false,
            shift: false,
            super_key: false,
            key: String::new(),
        };
        let mut key: Option<String> = None;
        // A literal "+" key is written `plus`; everything else splits on '+'.
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => chord.ctrl = true,
                "alt" | "opt" | "option" => chord.alt = true,
                "shift" => chord.shift = true,
                "super" | "cmd" | "command" | "win" | "meta" => chord.super_key = true,
                _ => {
                    if key.is_some() {
                        return Err(ChordError::MultipleKeys(text.to_string()));
                    }
                    key = Some(
                        normalize_key(part)
                            .ok_or_else(|| ChordError::UnknownKey(part.to_string()))?,
                    );
                }
            }
        }
        chord.key = key.ok_or_else(|| ChordError::NoKey(text.to_string()))?;
        Ok(chord)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifiers_and_key_in_any_order_and_case() {
        let c = Chord::parse("Shift+ALT+H").unwrap();
        assert!(c.shift && c.alt && !c.ctrl && !c.super_key);
        assert_eq!(c.key, "h");
        assert_eq!(Chord::parse("h+alt+shift").unwrap(), c);
    }

    #[test]
    fn normalizes_aliases() {
        assert_eq!(
            Chord::parse("cmd+enter").unwrap(),
            Chord::parse("super+return").unwrap()
        );
        assert_eq!(Chord::parse("alt+,").unwrap().key, "comma");
    }

    #[test]
    fn accepts_digits_and_function_keys() {
        assert_eq!(Chord::parse("alt+1").unwrap().key, "1");
        assert_eq!(Chord::parse("ctrl+f12").unwrap().key, "f12");
        assert_eq!(
            Chord::parse("ctrl+f25"),
            Err(ChordError::UnknownKey("f25".into()))
        );
    }

    #[test]
    fn rejects_malformed_chords() {
        assert_eq!(Chord::parse(""), Err(ChordError::Empty));
        assert!(matches!(
            Chord::parse("alt+shift"),
            Err(ChordError::NoKey(_))
        ));
        assert!(matches!(
            Chord::parse("a+b"),
            Err(ChordError::MultipleKeys(_))
        ));
        assert!(matches!(
            Chord::parse("alt+bogus"),
            Err(ChordError::UnknownKey(_))
        ));
    }
}
