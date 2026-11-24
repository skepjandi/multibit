//! `keyboard.json`: the Karabiner-Elements `karabiner.json` layout (`global`, `profiles[]` with
//! `simple_modifications`, `fn_function_keys`, `complex_modifications`, `devices`, ...), plus
//! an `openwindow` object for this daemon's own switches.
//!
//! Rules stay raw JSON so unknown fields round-trip; [`Config::build_engine`] validates and
//! compiles the selected profile.

use crate::compile::{
    compile_fn_function_keys, compile_rules, compile_simple, CompileError, Compiled, Condition,
};
use crate::engine::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} is not valid keyboard configuration: {source}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("{0}")]
    Invalid(String),
}

impl From<CompileError> for ModelError {
    fn from(e: CompileError) -> Self {
        Self::Invalid(e.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Complex {
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub parameters: Value,
    #[serde(default)]
    pub rules: Vec<Value>,
}

impl Default for Complex {
    fn default() -> Self {
        Self {
            parameters: Value::Null,
            rules: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub simple_modifications: Vec<Value>,
    #[serde(default)]
    pub fn_function_keys: Vec<Value>,
    #[serde(default)]
    pub complex_modifications: Complex,
    /// Per-device settings (`identifiers`, `ignore`, `simple_modifications`, ...). Kept for
    /// round-tripping; this backend cannot tell devices apart (see the compile warnings).
    #[serde(default)]
    pub devices: Vec<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Profile {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            selected: false,
            simple_modifications: vec![],
            fn_function_keys: vec![],
            complex_modifications: Complex::default(),
            devices: vec![],
            extra: Map::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    /// Remapping only runs when enabled; it starts disabled so a fresh install never grabs keys.
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Config {
    #[serde(default)]
    pub global: Value,
    #[serde(default)]
    pub openwindow: Settings,
    pub profiles: Vec<Profile>,
}

impl Default for Config {
    fn default() -> Self {
        let mut profile = Profile::new("Default profile");
        profile.selected = true;
        Self {
            global: json!({}),
            openwindow: Settings::default(),
            profiles: vec![profile],
        }
    }
}

/// What the engine needs, and what was left out while compiling.
pub struct Built {
    pub engine: Engine,
    pub warnings: Vec<String>,
    /// Some condition looks at the frontmost application / the input source, so the service
    /// has to keep those fresh.
    pub uses_frontmost: bool,
    pub uses_input_source: bool,
}

impl Config {
    /// Checks the structural invariants (at least one profile, exactly one selected, unique
    /// names) and that the selected profile compiles.
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.profiles.is_empty() {
            return Err(ModelError::Invalid(
                "at least one profile is required".into(),
            ));
        }
        if self.profiles.iter().filter(|p| p.selected).count() != 1 {
            return Err(ModelError::Invalid(
                "exactly one profile must be selected".into(),
            ));
        }
        for (i, p) in self.profiles.iter().enumerate() {
            if p.name.trim().is_empty() {
                return Err(ModelError::Invalid(format!("profiles[{i}].name is empty")));
            }
            if self.profiles[..i].iter().any(|q| q.name == p.name) {
                return Err(ModelError::Invalid(format!(
                    "duplicate profile `{}`",
                    p.name
                )));
            }
        }
        self.build_engine().map(|_| ())
    }

    pub fn selected(&self) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.selected)
    }

    pub fn selected_mut(&mut self) -> Option<&mut Profile> {
        self.profiles.iter_mut().find(|p| p.selected)
    }

    pub fn build_engine(&self) -> Result<Built, ModelError> {
        let profile = self
            .selected()
            .ok_or_else(|| ModelError::Invalid("no profile is selected".into()))?;
        let mut warnings = Vec::new();
        let mut take = |c: Compiled| {
            warnings.extend(c.warnings.iter().cloned());
            c
        };
        let simple = take(compile_simple(
            &profile.simple_modifications,
            "simple_modifications",
        )?);
        let complex = take(compile_rules(
            &profile.complex_modifications.rules,
            &profile.complex_modifications.parameters,
        )?);
        let fn_keys = take(compile_fn_function_keys(&profile.fn_function_keys)?);
        if profile.devices.iter().any(|d| {
            d.get("ignore").is_some()
                || d.get("simple_modifications").is_some()
                || d.get("manipulate_caps_lock_led").is_some()
        }) {
            warnings.push(
                "devices: per-device ignore / simple_modifications / caps lock LED are not applied \
                 (the OS event stream carries no device identity)"
                    .into(),
            );
        }
        let all = [&simple, &complex, &fn_keys];
        let uses = |f: fn(&Condition) -> bool| all.iter().any(|c| c.conditions().any(f));
        let uses_frontmost = uses(|c| matches!(c, Condition::FrontmostApplication { .. }));
        let uses_input_source = uses(|c| matches!(c, Condition::InputSource { .. }));
        Ok(Built {
            engine: Engine::new(simple, complex, fn_keys),
            warnings,
            uses_frontmost,
            uses_input_source,
        })
    }

    /// Missing file: defaults. A corrupt file is moved aside to `<name>.corrupt` and reported.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => {
                let note = ModelError::Read {
                    path: path.to_path_buf(),
                    source: e,
                };
                return (Self::default(), Some(note.to_string()));
            }
        };
        let parsed: Result<Self, _> = serde_json::from_slice(&bytes);
        match parsed {
            Ok(config) => match config.validate() {
                Ok(()) => (config, None),
                Err(e) => (config_with_rules_disabled(config), Some(e.to_string())),
            },
            Err(e) => {
                let aside = path.with_extension("json.corrupt");
                let _ = fs::rename(path, &aside);
                (
                    Self::default(),
                    Some(format!(
                        "{} was not valid ({e}); kept as {}",
                        path.display(),
                        aside.display()
                    )),
                )
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ModelError> {
        let write = |source| ModelError::Write {
            path: path.to_path_buf(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(write)?;
        }
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| ModelError::Invalid(e.to_string()))?;
        let tmp = path.with_extension("json.tmp");
        write_private(&tmp, &bytes).map_err(write)?;
        fs::rename(&tmp, path).map_err(write)
    }
}

/// A file that parses but does not compile must not apply half-valid rules: keep the profiles
/// (so the user can fix them) but turn remapping off.
fn config_with_rules_disabled(mut config: Config) -> Config {
    config.openwindow.enabled = false;
    config
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_with(rule: Value) -> Config {
        let mut c = Config::default();
        if let Some(p) = c.selected_mut() {
            p.complex_modifications.rules = vec![rule];
        }
        c
    }

    #[test]
    fn default_config_is_valid_and_disabled() {
        let c = Config::default();
        assert!(c.validate().is_ok());
        assert!(!c.openwindow.enabled);
    }

    #[test]
    fn karabiner_style_file_round_trips_unknown_fields() {
        let text = r#"{"global":{"show_in_menu_bar":false},"profiles":[{"name":"p","selected":true,
            "virtual_hid_keyboard":{"keyboard_type_v2":"ansi"},
            "simple_modifications":[{"from":{"key_code":"caps_lock"},"to":[{"key_code":"left_control"}]}]}]}"#;
        let config: Config = serde_json::from_str(text).unwrap();
        assert!(config.validate().is_ok());
        let again = serde_json::to_value(&config).unwrap();
        assert_eq!(
            again["profiles"][0]["virtual_hid_keyboard"]["keyboard_type_v2"],
            "ansi"
        );
        assert_eq!(again["global"]["show_in_menu_bar"], false);
    }

    #[test]
    fn unknown_key_names_are_errors_naming_the_path() {
        let c = config_with(json!({"manipulators":[{"type":"basic",
            "from":{"key_code":"nonsense"},"to":[{"key_code":"a"}]}]}));
        let message = c.validate().unwrap_err().to_string();
        assert!(
            message.contains("rules[0].manipulators[0].from.key_code"),
            "{message}"
        );
    }

    #[test]
    fn unsupported_features_warn_instead_of_vanishing() {
        let c = config_with(json!({"manipulators":[{"type":"basic",
            "from":{"key_code":"a"},
            "to":[{"set_caps_lock_led":{"led_state":"on"}}],
            "conditions":[{"type":"device_if","identifiers":[{"vendor_id":1}]}]}]}));
        let built = c.build_engine().unwrap();
        assert!(built
            .warnings
            .iter()
            .any(|w| w.contains("set_caps_lock_led")));
        assert!(built.warnings.iter().any(|w| w.contains("device identity")));
    }

    #[test]
    fn exactly_one_profile_must_be_selected() {
        let mut c = Config::default();
        c.profiles.push(Profile::new("second"));
        c.profiles[1].selected = true;
        assert!(c.validate().is_err());
    }

    #[test]
    fn save_then_load_round_trips_and_is_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keyboard.json");
        let mut c = Config::default();
        c.openwindow.enabled = true;
        c.save(&path).unwrap();
        let (loaded, note) = Config::load(&path);
        assert_eq!(note, None);
        assert_eq!(loaded, c);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
    }

    #[test]
    fn corrupt_file_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keyboard.json");
        fs::write(&path, b"{nope").unwrap();
        let (loaded, note) = Config::load(&path);
        assert_eq!(loaded, Config::default());
        assert!(note.unwrap().contains("kept as"));
        assert!(dir.path().join("keyboard.json.corrupt").exists());
    }
}
