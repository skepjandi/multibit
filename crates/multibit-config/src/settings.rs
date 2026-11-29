//! `config.toml`: parsing, defaults and validation. Every error names the offending key.
//!
//! ```toml
//! [tiling]
//! gap = 8            # between windows
//! outer_gap = 8      # between windows and the screen edge
//! main_ratio = 0.5   # 0.1 ..= 0.9
//! layout = "dwindle" # dwindle | tall | wide | fullscreen
//! workspaces = 10    # 1 ..= 99
//!
//! [[float_rules]]    # any field that is set must match; omitted = default rules
//! app = "Calculator"
//! title_contains = "Preferences"
//!
//! [hotkeys]          # merged over the defaults; `false` removes a default
//! "alt+h" = { method = "tiling.focus", params = { direction = "left" } }
//! "alt+q" = false
//! ```

use multibit_layout::Layout;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The message starts with the dotted key path that is wrong.
    #[error("{0}")]
    Invalid(String),
}

fn invalid<T>(message: impl Into<String>) -> Result<T, ConfigError> {
    Err(ConfigError::Invalid(message.into()))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TilingSettings {
    pub gap: f64,
    pub outer_gap: f64,
    pub main_ratio: f64,
    pub layout: Layout,
    pub workspaces: usize,
}

impl Default for TilingSettings {
    fn default() -> Self {
        Self {
            gap: 8.0,
            outer_gap: 8.0,
            main_ratio: 0.5,
            layout: Layout::Dwindle,
            workspaces: 10,
        }
    }
}

/// Windows matching every field that is set start out floating.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FloatRule {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_contains: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HotkeyAction {
    pub method: String,
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HotkeyEntry {
    /// Canonical chord text, see [`normalize_chord`].
    pub chord: String,
    pub action: HotkeyAction,
}

/// Serializes as a `{chord: {method, params}}` map.
#[derive(Debug, Clone, PartialEq)]
pub struct Hotkeys(pub Vec<HotkeyEntry>);

impl Serialize for Hotkeys {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for entry in &self.0 {
            map.serialize_entry(&entry.chord, &entry.action)?;
        }
        map.end()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Config {
    pub tiling: TilingSettings,
    pub float_rules: Vec<FloatRule>,
    pub hotkeys: Hotkeys,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tiling: TilingSettings::default(),
            float_rules: default_float_rules(),
            hotkeys: Hotkeys(default_hotkeys()),
        }
    }
}

impl Config {
    pub fn hotkey_entries(&self) -> &[HotkeyEntry] {
        &self.hotkeys.0
    }

    /// Read `path`. A missing file yields the defaults; any other failure is an error.
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(source) => Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    pub fn parse(text: &str) -> Result<Config, ConfigError> {
        let root: toml::Table = text
            .parse()
            .map_err(|e: toml::de::Error| ConfigError::Invalid(format!("invalid TOML: {e}")))?;
        reject_unknown(&root, &["tiling", "float_rules", "hotkeys"], "")?;
        let mut config = Config::default();
        if let Some(value) = root.get("tiling") {
            config.tiling = parse_tiling(value)?;
        }
        if let Some(value) = root.get("float_rules") {
            config.float_rules = parse_float_rules(value)?;
        }
        if let Some(value) = root.get("hotkeys") {
            config.hotkeys = Hotkeys(merge_hotkeys(config.hotkeys.0, value)?);
        }
        Ok(config)
    }
}

fn reject_unknown(table: &toml::Table, allowed: &[&str], path: &str) -> Result<(), ConfigError> {
    for key in table.keys() {
        if !allowed.contains(&key.as_str()) {
            let full = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            return invalid(format!(
                "unknown key `{full}` (allowed: {})",
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn as_table<'a>(value: &'a toml::Value, path: &str) -> Result<&'a toml::Table, ConfigError> {
    value.as_table().map_or_else(
        || {
            invalid(format!(
                "`{path}` must be a table, got {}",
                value.type_str()
            ))
        },
        Ok,
    )
}

fn number(table: &toml::Table, path: &str, key: &str, default: f64) -> Result<f64, ConfigError> {
    match table.get(key) {
        None => Ok(default),
        Some(toml::Value::Float(f)) => Ok(*f),
        Some(toml::Value::Integer(i)) => Ok(*i as f64),
        Some(other) => invalid(format!(
            "`{path}.{key}` must be a number, got {}",
            other.type_str()
        )),
    }
}

fn parse_tiling(value: &toml::Value) -> Result<TilingSettings, ConfigError> {
    let table = as_table(value, "tiling")?;
    reject_unknown(
        table,
        &["gap", "outer_gap", "main_ratio", "layout", "workspaces"],
        "tiling",
    )?;
    let defaults = TilingSettings::default();
    let gap = number(table, "tiling", "gap", defaults.gap)?;
    let outer_gap = number(table, "tiling", "outer_gap", defaults.outer_gap)?;
    let main_ratio = number(table, "tiling", "main_ratio", defaults.main_ratio)?;
    for (key, v) in [("gap", gap), ("outer_gap", outer_gap)] {
        if !(0.0..=500.0).contains(&v) {
            return invalid(format!("`tiling.{key}` must be between 0 and 500, got {v}"));
        }
    }
    if !(0.1..=0.9).contains(&main_ratio) {
        return invalid(format!(
            "`tiling.main_ratio` must be between 0.1 and 0.9, got {main_ratio}"
        ));
    }
    let layout = match table.get("layout") {
        None => defaults.layout,
        Some(toml::Value::String(name)) => Layout::parse(name).map_or_else(
            || {
                invalid(format!(
                    "`tiling.layout` unknown layout `{name}` (dwindle, tall, wide, fullscreen)"
                ))
            },
            Ok,
        )?,
        Some(other) => {
            return invalid(format!(
                "`tiling.layout` must be a string, got {}",
                other.type_str()
            ))
        }
    };
    let workspaces = match table.get("workspaces") {
        None => defaults.workspaces,
        Some(toml::Value::Integer(n)) if (1..=99).contains(n) => *n as usize,
        Some(toml::Value::Integer(n)) => {
            return invalid(format!("`tiling.workspaces` must be 1..=99, got {n}"))
        }
        Some(other) => {
            return invalid(format!(
                "`tiling.workspaces` must be an integer, got {}",
                other.type_str()
            ))
        }
    };
    Ok(TilingSettings {
        gap,
        outer_gap,
        main_ratio,
        layout,
        workspaces,
    })
}

fn parse_float_rules(value: &toml::Value) -> Result<Vec<FloatRule>, ConfigError> {
    let Some(items) = value.as_array() else {
        return invalid(format!(
            "`float_rules` must be an array of tables ([[float_rules]]), got {}",
            value.type_str()
        ));
    };
    let mut rules = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let path = format!("float_rules[{i}]");
        let table = as_table(item, &path)?;
        reject_unknown(table, &["app", "title_contains"], &path)?;
        let text = |key: &str| -> Result<Option<String>, ConfigError> {
            match table.get(key) {
                None => Ok(None),
                Some(toml::Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
                Some(toml::Value::String(_)) => {
                    invalid(format!("`{path}.{key}` must not be empty"))
                }
                Some(other) => invalid(format!(
                    "`{path}.{key}` must be a string, got {}",
                    other.type_str()
                )),
            }
        };
        let rule = FloatRule {
            app: text("app")?,
            title_contains: text("title_contains")?,
        };
        if rule.app.is_none() && rule.title_contains.is_none() {
            return invalid(format!("`{path}` needs `app` and/or `title_contains`"));
        }
        rules.push(rule);
    }
    Ok(rules)
}

fn toml_to_json(value: &toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::String(s.clone()),
        toml::Value::Integer(i) => json!(i),
        toml::Value::Float(f) => json!(f),
        toml::Value::Boolean(b) => json!(b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(a) => Value::Array(a.iter().map(toml_to_json).collect()),
        toml::Value::Table(t) => Value::Object(
            t.iter()
                .map(|(k, v)| (k.clone(), toml_to_json(v)))
                .collect(),
        ),
    }
}

fn merge_hotkeys(
    mut entries: Vec<HotkeyEntry>,
    value: &toml::Value,
) -> Result<Vec<HotkeyEntry>, ConfigError> {
    let table = as_table(value, "hotkeys")?;
    let mut seen: Vec<String> = Vec::new();
    for (raw, spec) in table {
        let path = format!("hotkeys.\"{raw}\"");
        let chord =
            normalize_chord(raw).map_err(|e| ConfigError::Invalid(format!("`{path}`: {e}")))?;
        if seen.contains(&chord) {
            return invalid(format!("`{path}` duplicates another binding for `{chord}`"));
        }
        seen.push(chord.clone());
        entries.retain(|e| e.chord != chord);
        match spec {
            toml::Value::Boolean(false) => continue,
            toml::Value::Table(spec) => {
                reject_unknown(spec, &["method", "params"], &path)?;
                let method = match spec.get("method") {
                    Some(toml::Value::String(m)) if !m.trim().is_empty() => m.trim().to_string(),
                    Some(_) => {
                        return invalid(format!("`{path}.method` must be a non-empty string"))
                    }
                    None => return invalid(format!("`{path}.method` is required")),
                };
                let params = match spec.get("params") {
                    None => Value::Null,
                    Some(p @ toml::Value::Table(_)) => toml_to_json(p),
                    Some(other) => {
                        return invalid(format!(
                            "`{path}.params` must be a table, got {}",
                            other.type_str()
                        ))
                    }
                };
                entries.push(HotkeyEntry {
                    chord,
                    action: HotkeyAction { method, params },
                });
            }
            other => {
                return invalid(format!(
                    "`{path}` must be {{ method = ..., params = ... }} or false, got {}",
                    other.type_str()
                ))
            }
        }
    }
    Ok(entries)
}

/// Canonical text of a chord: modifiers in the order `ctrl+alt+shift+super`, then the key,
/// all lowercase, aliases resolved (`cmd` -> `super`, `option` -> `alt`, `enter` -> `return`,
/// `,` -> `comma`, ...). Only syntax is checked here; whether the key exists is decided by the
/// platform's chord parser.
pub fn normalize_chord(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty chord".into());
    }
    let (mut ctrl, mut alt, mut shift, mut sup) = (false, false, false, false);
    let mut key: Option<String> = None;
    for part in text.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" | "opt" | "option" => alt = true,
            "shift" => shift = true,
            "super" | "cmd" | "command" | "win" | "meta" => sup = true,
            "" => return Err(format!("malformed chord `{text}`")),
            other => {
                if key.is_some() {
                    return Err(format!("chord `{text}` has more than one non-modifier key"));
                }
                let k = match other {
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
                    k => k,
                };
                key = Some(k.to_string());
            }
        }
    }
    let key = key.ok_or_else(|| format!("chord `{text}` has no key (modifiers only)"))?;
    let mut out = String::new();
    for (on, name) in [
        (ctrl, "ctrl"),
        (alt, "alt"),
        (shift, "shift"),
        (sup, "super"),
    ] {
        if on {
            out.push_str(name);
            out.push('+');
        }
    }
    out.push_str(&key);
    Ok(out)
}

fn default_float_rules() -> Vec<FloatRule> {
    if cfg!(target_os = "macos") {
        ["Calculator", "System Settings", "System Preferences"]
            .into_iter()
            .map(|app| FloatRule {
                app: Some(app.into()),
                title_contains: None,
            })
            .collect()
    } else {
        Vec::new()
    }
}

/// The built-in bindings, modeled on AeroSpace/i3 with `alt` as the modifier.
///
/// | chord | action |
/// |---|---|
/// | `alt+h/j/k/l` | focus left/down/up/right (crosses displays at the edge) |
/// | `alt+shift+h/j/k/l` | swap with the neighbor |
/// | `alt+1`..`alt+9`, `alt+0` | workspace 1..10 |
/// | `alt+shift+1`..`0` | move window to workspace 1..10 |
/// | `alt+comma` / `alt+period` | focus display left / right |
/// | `alt+shift+comma` / `alt+shift+period` | move window to display left / right |
/// | `alt+slash` | cycle layout |
/// | `alt+shift+space` | toggle floating |
/// | `alt+minus` / `alt+equal` | shrink / grow the main pane |
/// | `alt+shift+b` | balance (reset ratio) |
/// | `alt+shift+e` | enable/disable tiling |
/// | `shift+super+c` | macOS only: clipboard history popup (`menubar.clipboard.toggle`) |
pub fn default_hotkeys() -> Vec<HotkeyEntry> {
    let mut out = Vec::new();
    let mut add = |chord: &str, method: &str, params: Value| {
        out.push(HotkeyEntry {
            chord: chord.to_string(),
            action: HotkeyAction {
                method: method.to_string(),
                params,
            },
        });
    };
    let dirs = [("h", "left"), ("j", "down"), ("k", "up"), ("l", "right")];
    for (key, dir) in dirs {
        add(
            &format!("alt+{key}"),
            "tiling.focus",
            json!({ "direction": dir }),
        );
    }
    for (key, dir) in dirs {
        add(
            &format!("alt+shift+{key}"),
            "tiling.swap",
            json!({ "direction": dir }),
        );
    }
    for n in 1..=10usize {
        let key = n % 10;
        add(
            &format!("alt+{key}"),
            "tiling.workspace",
            json!({ "index": n }),
        );
    }
    for n in 1..=10usize {
        let key = n % 10;
        add(
            &format!("alt+shift+{key}"),
            "tiling.move_to_workspace",
            json!({ "index": n }),
        );
    }
    add(
        "alt+comma",
        "tiling.focus_display",
        json!({ "direction": "left" }),
    );
    add(
        "alt+period",
        "tiling.focus_display",
        json!({ "direction": "right" }),
    );
    add(
        "alt+shift+comma",
        "tiling.move_to_display",
        json!({ "direction": "left" }),
    );
    add(
        "alt+shift+period",
        "tiling.move_to_display",
        json!({ "direction": "right" }),
    );
    add("alt+slash", "tiling.cycle_layout", Value::Null);
    add("alt+shift+space", "tiling.toggle_float", Value::Null);
    add(
        "alt+minus",
        "tiling.resize",
        json!({ "direction": "left", "amount": 0.05 }),
    );
    add(
        "alt+equal",
        "tiling.resize",
        json!({ "direction": "right", "amount": 0.05 }),
    );
    add("alt+shift+b", "tiling.balance", Value::Null);
    add("alt+shift+e", "tiling.toggle_enabled", Value::Null);
    // The popup lives in the macOS menu bar helper; other OSes have no such method.
    if cfg!(target_os = "macos") {
        add("shift+super+c", "menubar.clipboard.toggle", Value::Null);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(text: &str) -> String {
        Config::parse(text).unwrap_err().to_string()
    }

    #[test]
    fn empty_file_is_the_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn missing_file_is_the_defaults() {
        let path = std::env::temp_dir().join("multibit-config-test-does-not-exist.toml");
        assert_eq!(Config::load(&path).unwrap(), Config::default());
    }

    #[test]
    fn default_chords_are_canonical_and_unique() {
        let entries = default_hotkeys();
        for e in &entries {
            assert_eq!(normalize_chord(&e.chord).unwrap(), e.chord);
        }
        let mut chords: Vec<_> = entries.iter().map(|e| &e.chord).collect();
        chords.sort();
        chords.dedup();
        assert_eq!(chords.len(), entries.len());
        assert!(entries.len() > 30);
    }

    #[test]
    fn parses_every_section() {
        let c = Config::parse(
            r#"
            [tiling]
            gap = 4
            outer_gap = 2.5
            main_ratio = 0.6
            layout = "tall"
            workspaces = 5

            [[float_rules]]
            app = "Zoom"
            [[float_rules]]
            title_contains = "Preferences"
            app = "Finder"

            [hotkeys]
            "Option+Shift+H" = { method = "tiling.balance" }
            "cmd+return" = { method = "tiling.focus", params = { direction = "left" } }
            "alt+q" = false
            "#,
        )
        .unwrap();
        assert_eq!(c.tiling.gap, 4.0);
        assert_eq!(c.tiling.outer_gap, 2.5);
        assert_eq!(c.tiling.main_ratio, 0.6);
        assert_eq!(c.tiling.layout, Layout::Tall);
        assert_eq!(c.tiling.workspaces, 5);
        assert_eq!(c.float_rules.len(), 2);
        assert_eq!(c.float_rules[0].app.as_deref(), Some("Zoom"));
        let find = |chord: &str| c.hotkeys.0.iter().find(|e| e.chord == chord);
        // Overrides the default for the same canonical chord, no duplicate left.
        assert_eq!(find("alt+shift+h").unwrap().action.method, "tiling.balance");
        assert_eq!(
            c.hotkeys
                .0
                .iter()
                .filter(|e| e.chord == "alt+shift+h")
                .count(),
            1
        );
        assert_eq!(
            find("super+return").unwrap().action.params,
            json!({"direction": "left"})
        );
    }

    #[test]
    fn false_removes_a_default_binding() {
        let c = Config::parse("[hotkeys]\n\"alt+h\" = false").unwrap();
        assert!(c.hotkeys.0.iter().all(|e| e.chord != "alt+h"));
        assert_eq!(c.hotkeys.0.len(), default_hotkeys().len() - 1);
    }

    #[test]
    fn explicit_empty_float_rules_clear_the_defaults() {
        assert!(Config::parse("float_rules = []")
            .unwrap()
            .float_rules
            .is_empty());
    }

    #[test]
    fn errors_name_the_bad_key() {
        assert!(err("[tiling]\ngap = \"wide\"").contains("`tiling.gap` must be a number"));
        assert!(err("[tiling]\ngap = -1").contains("`tiling.gap`"));
        assert!(err("[tiling]\nmain_ratio = 2").contains("`tiling.main_ratio`"));
        assert!(err("[tiling]\nlayout = \"spiral\"").contains("`tiling.layout`"));
        assert!(err("[tiling]\nworkspaces = 0").contains("`tiling.workspaces`"));
        assert!(err("[tiling]\ngapp = 1").contains("unknown key `tiling.gapp`"));
        assert!(err("[tilng]\ngap = 1").contains("unknown key `tilng`"));
        assert!(err("[[float_rules]]\nfoo = 1").contains("`float_rules[0].foo`"));
        assert!(err("[[float_rules]]").contains("`float_rules[0]` needs"));
        assert!(err("[[float_rules]]\napp = 3").contains("`float_rules[0].app`"));
        assert!(err("[hotkeys]\n\"alt+h\" = 3").contains("`hotkeys.\"alt+h\"`"));
        assert!(err("[hotkeys]\n\"alt+h\" = { params = {} }").contains(".method` is required"));
        assert!(err("[hotkeys]\n\"alt+h\" = { method = \"x\", params = 1 }")
            .contains(".params` must be a table"));
        assert!(err("[hotkeys]\n\"alt+shift\" = { method = \"x\" }").contains("no key"));
        assert!(
            err("[hotkeys]\n\"alt+a\" = { method = \"x\" }\n\"opt+A\" = { method = \"y\" }")
                .contains("duplicates")
        );
        assert!(err("[tiling\n").contains("invalid TOML"));
    }

    #[test]
    fn normalizes_chords() {
        assert_eq!(normalize_chord("Shift+Option+H").unwrap(), "alt+shift+h");
        assert_eq!(normalize_chord("cmd+enter").unwrap(), "super+return");
        assert_eq!(normalize_chord("ctrl+,").unwrap(), "ctrl+comma");
        assert!(normalize_chord("a+b").is_err());
        assert!(normalize_chord("alt+").is_err());
    }

    #[test]
    fn serializes_hotkeys_as_a_map() {
        let v = serde_json::to_value(Config::default()).unwrap();
        assert_eq!(v["hotkeys"]["alt+h"]["method"], "tiling.focus");
        assert_eq!(v["tiling"]["layout"], "dwindle");
    }

    #[test]
    fn accepts_menubar_methods_as_hotkey_actions() {
        let c = Config::parse(
            r#"
            [hotkeys]
            "alt+shift+m" = { method = "menubar.toggle", params = { section = "hidden" } }
            "alt+shift+s" = { method = "menubar.search.show" }
            "#,
        )
        .unwrap();
        let find = |chord: &str| c.hotkeys.0.iter().find(|e| e.chord == chord).unwrap();
        assert_eq!(find("alt+shift+m").action.method, "menubar.toggle");
        assert_eq!(
            find("alt+shift+m").action.params,
            serde_json::json!({ "section": "hidden" })
        );
        assert_eq!(find("alt+shift+s").action.method, "menubar.search.show");
        // The only default menu bar binding is the clipboard popup, and only on macOS.
        assert!(default_hotkeys()
            .iter()
            .filter(|e| e.action.method.starts_with("menubar."))
            .all(|e| cfg!(target_os = "macos") && e.action.method == "menubar.clipboard.toggle"));
    }
}
