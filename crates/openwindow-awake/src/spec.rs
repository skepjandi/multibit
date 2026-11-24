//! Data model of the `awake.*` protocol: sessions, conditions, triggers and settings.
//!
//! Parsing from request params is strict (unknown keys and keys that do not belong to the
//! chosen mode or type are rejected by name) so a typo never silently changes behavior.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

pub const MAX_SESSION_SECS: u64 = 30 * 24 * 3600;
pub const MAX_TRIGGERS: usize = 100;
const MAX_NAME_CHARS: usize = 100;
const MAX_QUICK_DURATIONS: usize = 12;
const MAX_DRIVE_VOLUMES: usize = 16;

// ---- Sessions ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Mode {
    Indefinite,
    Duration {
        seconds: u64,
    },
    Until {
        #[serde(skip_serializing_if = "Option::is_none")]
        until_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        local_time: Option<String>,
    },
    WhileApp {
        app: String,
    },
    WhileDownload {
        #[serde(skip_serializing_if = "Option::is_none")]
        dir: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionSpec {
    #[serde(flatten)]
    pub mode: Mode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_display_sleep: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_on_low_battery_pct: Option<u8>,
}

impl SessionSpec {
    pub fn indefinite() -> Self {
        Self {
            mode: Mode::Indefinite,
            allow_display_sleep: None,
            end_on_low_battery_pct: None,
        }
    }

    pub fn from_value(value: &Value) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            mode: String,
            seconds: Option<u64>,
            until_ms: Option<u64>,
            local_time: Option<String>,
            app: Option<String>,
            dir: Option<String>,
            allow_display_sleep: Option<bool>,
            end_on_low_battery_pct: Option<u8>,
        }
        let raw: Raw =
            serde_json::from_value(value.clone()).map_err(|e| format!("invalid session: {e}"))?;
        let mode = raw.mode.as_str();
        let given = [
            ("seconds", raw.seconds.is_some()),
            ("until_ms", raw.until_ms.is_some()),
            ("local_time", raw.local_time.is_some()),
            ("app", raw.app.is_some()),
            ("dir", raw.dir.is_some()),
        ];
        let allowed: &[&str] = match mode {
            "indefinite" => &[],
            "duration" => &["seconds"],
            "until" => &["until_ms", "local_time"],
            "while_app" => &["app"],
            "while_download" => &["dir"],
            other => {
                return Err(format!(
                    "unknown mode: {other} (indefinite, duration, until, while_app, while_download)"
                ))
            }
        };
        if let Some((key, _)) = given
            .iter()
            .find(|(key, set)| *set && !allowed.contains(key))
        {
            return Err(format!("{key} is not valid for mode {mode}"));
        }
        let mode = match mode {
            "indefinite" => Mode::Indefinite,
            "duration" => Mode::Duration {
                seconds: raw.seconds.ok_or("mode duration needs seconds")?,
            },
            "until" => Mode::Until {
                until_ms: raw.until_ms,
                local_time: raw.local_time,
            },
            "while_app" => Mode::WhileApp {
                app: raw.app.ok_or("mode while_app needs app")?,
            },
            _ => Mode::WhileDownload { dir: raw.dir },
        };
        let spec = Self {
            mode,
            allow_display_sleep: raw.allow_display_sleep,
            end_on_low_battery_pct: raw.end_on_low_battery_pct,
        };
        spec.validate()?;
        Ok(spec)
    }

    pub fn validate(&self) -> Result<(), String> {
        match &self.mode {
            Mode::Indefinite => {}
            Mode::Duration { seconds } => {
                if !(1..=MAX_SESSION_SECS).contains(seconds) {
                    return Err(format!("seconds must be 1..={MAX_SESSION_SECS}"));
                }
            }
            Mode::Until {
                until_ms,
                local_time,
            } => match (until_ms, local_time) {
                (Some(_), None) => {}
                (None, Some(text)) => {
                    parse_local_time(text)?;
                }
                _ => return Err("mode until needs exactly one of until_ms, local_time".into()),
            },
            Mode::WhileApp { app } => require_text(app, "app")?,
            Mode::WhileDownload { dir } => {
                if let Some(dir) = dir {
                    require_absolute(dir, "dir")?;
                }
            }
        }
        if let Some(pct) = self.end_on_low_battery_pct {
            check_percent(pct, "end_on_low_battery_pct")?;
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for SessionSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Self::from_value(&value).map_err(serde::de::Error::custom)
    }
}

/// `HH:MM` (24 hour) to (hour, minute).
pub fn parse_local_time(text: &str) -> Result<(u32, u32), String> {
    let bad = || format!("local_time must be HH:MM (24 hour), got {text:?}");
    let (h, m) = text.split_once(':').ok_or_else(bad)?;
    let (h, m): (u32, u32) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
    if h > 23 || m > 59 {
        return Err(bad());
    }
    Ok((h, m))
}

fn require_text(value: &str, key: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        Err(format!("{key} must not be empty"))
    } else {
        Ok(())
    }
}

fn require_absolute(value: &str, key: &str) -> Result<(), String> {
    if std::path::Path::new(value).is_absolute() {
        Ok(())
    } else {
        Err(format!("{key} must be an absolute path"))
    }
}

fn check_percent(value: u8, key: &str) -> Result<(), String> {
    if (1..=99).contains(&value) {
        Ok(())
    } else {
        Err(format!("{key} must be 1..=99"))
    }
}

// ---- Conditions -------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    ExternalDisplay,
    UsbDevice {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    BluetoothDevice {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    AppRunning {
        app: String,
    },
    AppFrontmost {
        app: String,
    },
    BatteryCharging,
    BatteryLevel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        above: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        below: Option<u8>,
    },
    AcPower,
    IpAddress {
        address: String,
    },
    Wifi {
        ssid: String,
    },
    Vpn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    AudioOutput {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        headphones: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    VolumeMounted {
        volume: String,
    },
    CpuUsage {
        above: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        for_secs: Option<u32>,
    },
    Downloading {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dir: Option<String>,
    },
}

impl Kind {
    fn allowed_keys(type_name: &str) -> Option<&'static [&'static str]> {
        Some(match type_name {
            "external_display" | "battery_charging" | "ac_power" => &[],
            "usb_device" | "bluetooth_device" | "vpn" => &["name"],
            "app_running" | "app_frontmost" => &["app"],
            "battery_level" => &["above", "below"],
            "ip_address" => &["address"],
            "wifi" => &["ssid"],
            "audio_output" => &["headphones", "name"],
            "volume_mounted" => &["volume"],
            "cpu_usage" => &["above", "for_secs"],
            "downloading" => &["dir"],
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    #[serde(flatten)]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub negate: bool,
}

impl Condition {
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("a condition must be an object")?;
        let type_name = object
            .get("type")
            .and_then(Value::as_str)
            .ok_or("a condition needs a string `type`")?;
        let allowed = Kind::allowed_keys(type_name).ok_or_else(|| {
            format!("unknown condition type: {type_name} (see docs/wiki/awake.md)")
        })?;
        if let Some(key) = object
            .keys()
            .find(|k| !matches!(k.as_str(), "type" | "negate") && !allowed.contains(&k.as_str()))
        {
            return Err(format!("{key} is not valid for condition {type_name}"));
        }
        let condition: Self = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid condition {type_name}: {e}"))?;
        condition.validate()?;
        Ok(condition)
    }

    pub fn validate(&self) -> Result<(), String> {
        let named = |value: &Option<String>, key: &str| match value {
            Some(v) => require_text(v, key),
            None => Ok(()),
        };
        match &self.kind {
            Kind::UsbDevice { name } | Kind::BluetoothDevice { name } | Kind::Vpn { name } => {
                named(name, "name")
            }
            Kind::AppRunning { app } | Kind::AppFrontmost { app } => require_text(app, "app"),
            Kind::BatteryLevel { above, below } => {
                if above.is_none() && below.is_none() {
                    return Err("battery_level needs above or below".into());
                }
                for value in [above, below].into_iter().flatten() {
                    if *value > 100 {
                        return Err("battery_level values must be 0..=100".into());
                    }
                }
                Ok(())
            }
            Kind::IpAddress { address } => require_text(address, "address"),
            Kind::Wifi { ssid } => require_text(ssid, "ssid"),
            Kind::AudioOutput { name, .. } => named(name, "name"),
            Kind::VolumeMounted { volume } => require_text(volume, "volume"),
            Kind::CpuUsage { above, for_secs } => {
                if !(1..=100).contains(above) {
                    return Err("cpu_usage above must be 1..=100".into());
                }
                if for_secs.is_some_and(|s| s > 3600) {
                    return Err("cpu_usage for_secs must be 0..=3600".into());
                }
                Ok(())
            }
            Kind::Downloading { dir } => match dir {
                Some(dir) => require_absolute(dir, "dir"),
                None => Ok(()),
            },
            Kind::ExternalDisplay | Kind::BatteryCharging | Kind::AcPower => Ok(()),
        }
    }
}

// ---- Triggers ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    #[default]
    All,
    Any,
}

fn enabled_default() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    pub id: u64,
    pub name: String,
    #[serde(default = "enabled_default")]
    pub enabled: bool,
    #[serde(rename = "match", default)]
    pub match_mode: MatchMode,
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub allow_display_sleep: Option<bool>,
}

/// The editable fields of a trigger as they arrive in `awake.triggers.add` / `.update`.
#[derive(Debug, Default)]
pub struct TriggerPatch {
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub match_mode: Option<MatchMode>,
    pub conditions: Option<Vec<Condition>>,
    /// `Some(None)` clears the override.
    pub allow_display_sleep: Option<Option<bool>>,
}

impl TriggerPatch {
    /// `with_id`: `awake.triggers.update` also carries the trigger `id`.
    pub fn from_params(params: &Value, with_id: bool) -> Result<Self, String> {
        let object = params.as_object().ok_or("params must be an object")?;
        reject_unknown_keys(
            object,
            if with_id {
                &[
                    "id",
                    "name",
                    "enabled",
                    "match",
                    "conditions",
                    "allow_display_sleep",
                ]
            } else {
                &[
                    "name",
                    "enabled",
                    "match",
                    "conditions",
                    "allow_display_sleep",
                ]
            },
        )?;
        let mut patch = Self::default();
        if let Some(v) = object.get("name") {
            let name = v.as_str().ok_or("params.name must be a string")?.trim();
            require_text(name, "name")?;
            if name.chars().count() > MAX_NAME_CHARS {
                return Err(format!("name is longer than {MAX_NAME_CHARS} characters"));
            }
            patch.name = Some(name.to_string());
        }
        if let Some(v) = object.get("enabled") {
            patch.enabled = Some(v.as_bool().ok_or("params.enabled must be a boolean")?);
        }
        if let Some(v) = object.get("match") {
            patch.match_mode = Some(
                serde_json::from_value(v.clone())
                    .map_err(|_| "params.match must be \"all\" or \"any\"".to_string())?,
            );
        }
        if let Some(v) = object.get("conditions") {
            let items = v.as_array().ok_or("params.conditions must be an array")?;
            if items.is_empty() {
                return Err("a trigger needs at least one condition".into());
            }
            patch.conditions = Some(
                items
                    .iter()
                    .map(Condition::from_value)
                    .collect::<Result<_, _>>()?,
            );
        }
        match object.get("allow_display_sleep") {
            None => {}
            Some(Value::Null) => patch.allow_display_sleep = Some(None),
            Some(Value::Bool(b)) => patch.allow_display_sleep = Some(Some(*b)),
            Some(_) => return Err("params.allow_display_sleep must be a boolean or null".into()),
        }
        Ok(patch)
    }

    pub fn into_new_trigger(self, id: u64) -> Result<Trigger, String> {
        Ok(Trigger {
            id,
            name: self.name.ok_or("params.name is required")?,
            enabled: self.enabled.unwrap_or(true),
            match_mode: self.match_mode.unwrap_or_default(),
            conditions: self.conditions.ok_or("params.conditions is required")?,
            allow_display_sleep: self.allow_display_sleep.unwrap_or(None),
        })
    }

    pub fn apply(self, trigger: &mut Trigger) {
        if let Some(v) = self.name {
            trigger.name = v;
        }
        if let Some(v) = self.enabled {
            trigger.enabled = v;
        }
        if let Some(v) = self.match_mode {
            trigger.match_mode = v;
        }
        if let Some(v) = self.conditions {
            trigger.conditions = v;
        }
        if let Some(v) = self.allow_display_sleep {
            trigger.allow_display_sleep = v;
        }
    }
}

fn reject_unknown_keys(object: &Map<String, Value>, allowed: &[&str]) -> Result<(), String> {
    match object.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(key) => Err(format!("unknown param: {key}")),
        None => Ok(()),
    }
}

// ---- Settings ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DriveAlive {
    pub enabled: bool,
    pub volumes: Vec<String>,
    pub interval_secs: u64,
}

impl Default for DriveAlive {
    fn default() -> Self {
        Self {
            enabled: false,
            volumes: Vec::new(),
            interval_secs: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub allow_display_sleep: bool,
    pub screensaver_after_mins: Option<u32>,
    pub end_on_low_battery_pct: Option<u8>,
    pub start_on_launch: bool,
    pub default_session: SessionSpec,
    pub quick_durations_secs: Vec<u64>,
    pub closed_display: bool,
    pub drive_alive: DriveAlive,
    pub show_remaining: bool,
    pub clock_24h: bool,
    pub icon_idle: Option<String>,
    pub icon_active: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            allow_display_sleep: false,
            screensaver_after_mins: None,
            end_on_low_battery_pct: None,
            start_on_launch: false,
            default_session: SessionSpec::indefinite(),
            quick_durations_secs: vec![900, 1800, 3600, 7200, 14400, 28800],
            closed_display: false,
            drive_alive: DriveAlive::default(),
            show_remaining: true,
            clock_24h: true,
            icon_idle: None,
            icon_active: None,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(mins) = self.screensaver_after_mins {
            if !(1..=240).contains(&mins) {
                return Err("screensaver_after_mins must be 1..=240 or null".into());
            }
        }
        if let Some(pct) = self.end_on_low_battery_pct {
            check_percent(pct, "end_on_low_battery_pct")?;
        }
        self.default_session.validate()?;
        let durations = &self.quick_durations_secs;
        if durations.is_empty() || durations.len() > MAX_QUICK_DURATIONS {
            return Err(format!(
                "quick_durations_secs needs 1..={MAX_QUICK_DURATIONS} entries"
            ));
        }
        if durations
            .iter()
            .any(|s| !(1..=MAX_SESSION_SECS).contains(s))
        {
            return Err(format!(
                "quick_durations_secs entries must be 1..={MAX_SESSION_SECS}"
            ));
        }
        let drive = &self.drive_alive;
        if !(5..=3600).contains(&drive.interval_secs) {
            return Err("drive_alive.interval_secs must be 5..=3600".into());
        }
        if drive.volumes.len() > MAX_DRIVE_VOLUMES {
            return Err(format!(
                "drive_alive.volumes holds at most {MAX_DRIVE_VOLUMES} paths"
            ));
        }
        for volume in &drive.volumes {
            require_absolute(volume, "drive_alive.volumes entries")?;
        }
        for (key, icon) in [
            ("icon_idle", &self.icon_idle),
            ("icon_active", &self.icon_active),
        ] {
            if let Some(path) = icon {
                require_absolute(path, key)?;
            }
        }
        Ok(())
    }

    /// Apply `patch` (a partial settings object). Top-level keys replace; `drive_alive` merges
    /// key by key. Unknown keys and invalid values are errors and leave `self` untouched.
    pub fn merged(&self, patch: &Value) -> Result<Self, String> {
        let patch = patch.as_object().ok_or("params must be an object")?;
        let mut current = serde_json::to_value(self).map_err(|e| e.to_string())?;
        let Some(object) = current.as_object_mut() else {
            return Err("settings did not serialize to an object".into());
        };
        for (key, value) in patch {
            match (key.as_str(), object.get_mut(key), value) {
                ("drive_alive", Some(Value::Object(existing)), Value::Object(update)) => {
                    existing.extend(update.iter().map(|(k, v)| (k.clone(), v.clone())));
                }
                _ => {
                    object.insert(key.clone(), value.clone());
                }
            }
        }
        let merged: Self =
            serde_json::from_value(current).map_err(|e| format!("invalid settings: {e}"))?;
        merged.validate()?;
        Ok(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn session_round_trips_and_rejects_foreign_keys() {
        let spec = SessionSpec::from_value(&json!({"mode": "duration", "seconds": 90})).unwrap();
        assert_eq!(spec.mode, Mode::Duration { seconds: 90 });
        assert_eq!(
            serde_json::to_value(&spec).unwrap(),
            json!({"mode": "duration", "seconds": 90})
        );
        assert!(
            SessionSpec::from_value(&json!({"mode": "duration", "seconds": 5, "app": "x"}))
                .unwrap_err()
                .contains("app is not valid for mode duration")
        );
        assert!(SessionSpec::from_value(&json!({"mode": "indefinite", "bogus": 1})).is_err());
        assert!(SessionSpec::from_value(&json!({"mode": "duration", "seconds": 0})).is_err());
        assert!(SessionSpec::from_value(&json!({"mode": "until"})).is_err());
        assert!(SessionSpec::from_value(
            &json!({"mode": "until", "until_ms": 5, "local_time": "10:00"})
        )
        .is_err());
        assert!(SessionSpec::from_value(&json!({"mode": "until", "local_time": "25:00"})).is_err());
        assert!(SessionSpec::from_value(&json!({"mode": "nope"}))
            .unwrap_err()
            .contains("unknown mode"));
    }

    #[test]
    fn conditions_validate_per_type() {
        let ok = Condition::from_value(&json!({"type": "wifi", "ssid": "Home", "negate": true}));
        assert!(ok.unwrap().negate);
        for bad in [
            json!({"type": "wifi"}),
            json!({"type": "wifi", "ssid": "x", "name": "y"}),
            json!({"type": "battery_level"}),
            json!({"type": "battery_level", "above": 101}),
            json!({"type": "cpu_usage", "above": 0}),
            json!({"type": "cpu_usage", "above": 50, "for_secs": 4000}),
            json!({"type": "downloading", "dir": "relative"}),
            json!({"type": "mystery"}),
            json!("wifi"),
        ] {
            assert!(Condition::from_value(&bad).is_err(), "{bad}");
        }
        let c = Condition::from_value(&json!({"type": "usb_device"})).unwrap();
        assert_eq!(c.kind, Kind::UsbDevice { name: None });
    }

    #[test]
    fn trigger_patch_requires_conditions_and_name() {
        let patch = TriggerPatch::from_params(&json!({"name": "Work"}), false).unwrap();
        assert!(patch.into_new_trigger(1).is_err());
        assert!(TriggerPatch::from_params(&json!({"conditions": []}), false).is_err());
        assert!(TriggerPatch::from_params(&json!({"id": 3}), false).is_err());
        let patch = TriggerPatch::from_params(
            &json!({"name": " Work ", "conditions": [{"type": "ac_power"}], "match": "any"}),
            false,
        )
        .unwrap();
        let t = patch.into_new_trigger(7).unwrap();
        assert_eq!((t.id, t.name.as_str(), t.enabled), (7, "Work", true));
        assert_eq!(t.match_mode, MatchMode::Any);
    }

    #[test]
    fn settings_merge_is_partial_and_strict() {
        let base = Settings::default();
        let next = base
            .merged(&json!({"screensaver_after_mins": 10, "drive_alive": {"enabled": true}}))
            .unwrap();
        assert_eq!(next.screensaver_after_mins, Some(10));
        assert!(next.drive_alive.enabled);
        assert_eq!(next.drive_alive.interval_secs, 60);
        let cleared = next
            .merged(&json!({"screensaver_after_mins": null}))
            .unwrap();
        assert_eq!(cleared.screensaver_after_mins, None);
        assert!(base.merged(&json!({"nope": 1})).is_err());
        assert!(base.merged(&json!({"screensaver_after_mins": 0})).is_err());
        assert!(base.merged(&json!({"quick_durations_secs": []})).is_err());
        assert!(base
            .merged(&json!({"drive_alive": {"volumes": ["rel"]}}))
            .is_err());
        let swapped = base
            .merged(&json!({"default_session": {"mode": "duration", "seconds": 600}}))
            .unwrap();
        assert_eq!(
            swapped.default_session.mode,
            Mode::Duration { seconds: 600 }
        );
    }

    #[test]
    fn default_settings_are_valid() {
        assert!(Settings::default().validate().is_ok());
    }
}
