//! Trigger evaluation: conditions against an [`Environment`]. Pure apart from the sustained-CPU
//! bookkeeping, so every rule is testable with a hand-built environment.

use crate::env::{Environment, Needs};
use crate::spec::{Condition, Kind, MatchMode, Trigger};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A partial-download file counts as live for this long after its last modification.
pub const DOWNLOAD_QUIET_MS: u64 = 30_000;

#[derive(Debug, Default)]
pub struct Evaluator {
    /// (trigger id, condition index) -> when CPU first stayed above the threshold.
    cpu_since: HashMap<(u64, usize), u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TriggerResult {
    pub active: bool,
    /// Why a condition could not be evaluated; such a condition counts as not met.
    pub error: Option<String>,
}

impl Evaluator {
    pub fn trigger(
        &mut self,
        trigger: &Trigger,
        env: &Environment,
        now_ms: u64,
        default_download_dir: &Path,
    ) -> TriggerResult {
        let mut error = None;
        let results: Vec<bool> = trigger
            .conditions
            .iter()
            .enumerate()
            .map(|(index, condition)| {
                match self.condition(
                    (trigger.id, index),
                    condition,
                    env,
                    now_ms,
                    default_download_dir,
                ) {
                    Ok(met) => met,
                    Err(reason) => {
                        error.get_or_insert(reason);
                        false
                    }
                }
            })
            .collect();
        let active = match trigger.match_mode {
            MatchMode::All => !results.is_empty() && results.iter().all(|met| *met),
            MatchMode::Any => results.iter().any(|met| *met),
        };
        TriggerResult { active, error }
    }

    /// Forget sustained-CPU state of triggers that no longer exist or are disabled.
    pub fn retain_triggers(&mut self, live: impl Fn(u64) -> bool) {
        self.cpu_since.retain(|(id, _), _| live(*id));
    }

    fn condition(
        &mut self,
        key: (u64, usize),
        condition: &Condition,
        env: &Environment,
        now_ms: u64,
        default_download_dir: &Path,
    ) -> Result<bool, String> {
        // A negated condition that cannot be evaluated stays "not met": negation must not turn
        // "unknown" into "true".
        let met = self.raw(key, &condition.kind, env, now_ms, default_download_dir)?;
        Ok(met != condition.negate)
    }

    fn raw(
        &mut self,
        key: (u64, usize),
        kind: &Kind,
        env: &Environment,
        now_ms: u64,
        default_download_dir: &Path,
    ) -> Result<bool, String> {
        Ok(match kind {
            Kind::ExternalDisplay => {
                supported(env, "displays")?;
                env.external_displays > 0
            }
            Kind::UsbDevice { name } => {
                supported(env, "usb")?;
                any_named(&env.usb, name.as_deref())
            }
            Kind::BluetoothDevice { name } => {
                supported(env, "bluetooth")?;
                any_named(&env.bluetooth, name.as_deref())
            }
            Kind::AppRunning { app } => {
                supported(env, "apps")?;
                env.apps.iter().any(|a| same_app(a, app))
            }
            Kind::AppFrontmost { app } => {
                supported(env, "frontmost")?;
                env.frontmost.as_deref().is_some_and(|a| same_app(a, app))
            }
            Kind::BatteryCharging => {
                supported(env, "battery")?;
                env.battery.as_ref().is_some_and(|b| b.charging)
            }
            Kind::BatteryLevel { above, below } => {
                supported(env, "battery")?;
                env.battery.as_ref().is_some_and(|b| {
                    above.map_or(true, |a| b.percent >= f32::from(a))
                        && below.map_or(true, |v| b.percent <= f32::from(v))
                })
            }
            Kind::AcPower => {
                supported(env, "battery")?;
                // No battery reported on a working probe: a desktop, which is always on AC.
                env.battery.as_ref().map_or(true, |b| b.ac)
            }
            Kind::IpAddress { address } => {
                supported(env, "ips")?;
                env.ips.iter().any(|ip| ip_matches(ip, address))
            }
            Kind::Wifi { ssid } => {
                supported(env, "wifi")?;
                env.wifi.as_deref() == Some(ssid.as_str())
            }
            Kind::Vpn { name } => {
                supported(env, "vpn")?;
                any_named(&env.vpn, name.as_deref())
            }
            Kind::AudioOutput { headphones, name } => {
                supported(env, "audio")?;
                audio_matches(env, *headphones, name.as_deref())
            }
            Kind::VolumeMounted { volume } => {
                supported(env, "volumes")?;
                env.volumes.iter().any(|v| {
                    v.name.eq_ignore_ascii_case(volume)
                        || v.path.trim_end_matches('/') == volume.trim_end_matches('/')
                })
            }
            Kind::CpuUsage { above, for_secs } => {
                supported(env, "cpu")?;
                self.cpu_sustained(
                    key,
                    env.cpu_percent >= f32::from(*above),
                    u64::from(for_secs.unwrap_or(0)) * 1000,
                    now_ms,
                )
            }
            Kind::Downloading { dir } => {
                supported(env, "downloads")?;
                let dir = dir
                    .as_deref()
                    .map_or_else(|| default_download_dir.to_path_buf(), PathBuf::from);
                env.download_activity_ms
                    .get(&dir.display().to_string())
                    .is_some_and(|ms| now_ms.saturating_sub(*ms) <= DOWNLOAD_QUIET_MS)
            }
        })
    }

    fn cpu_sustained(&mut self, key: (u64, usize), above: bool, hold_ms: u64, now_ms: u64) -> bool {
        if !above {
            self.cpu_since.remove(&key);
            return false;
        }
        let since = *self.cpu_since.entry(key).or_insert(now_ms);
        now_ms.saturating_sub(since) >= hold_ms
    }
}

fn supported(env: &Environment, field: &str) -> Result<(), String> {
    match env.unsupported.get(field) {
        Some(reason) => Err(format!("{field}: {reason}")),
        None => Ok(()),
    }
}

/// Case-insensitive, `.app` suffix ignored.
pub fn normalize_app(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    lower.strip_suffix(".app").unwrap_or(&lower).to_string()
}

pub fn same_app(a: &str, b: &str) -> bool {
    normalize_app(a) == normalize_app(b)
}

fn any_named(items: &[String], needle: Option<&str>) -> bool {
    match needle {
        None => !items.is_empty(),
        Some(needle) => {
            let needle = needle.to_lowercase();
            items.iter().any(|i| i.to_lowercase().contains(&needle))
        }
    }
}

fn ip_matches(ip: &str, pattern: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => ip.to_lowercase().starts_with(&prefix.to_lowercase()),
        None => ip.eq_ignore_ascii_case(pattern),
    }
}

fn audio_matches(env: &Environment, headphones: Option<bool>, name: Option<&str>) -> bool {
    let in_use: Vec<_> = if env.audio.iter().any(|o| o.active) {
        env.audio.iter().filter(|o| o.active).collect()
    } else {
        env.audio.iter().collect()
    };
    let needle = name.map(str::to_lowercase);
    in_use.into_iter().any(|output| {
        let by_name = needle
            .as_deref()
            .map_or(true, |n| output.name.to_lowercase().contains(n));
        let by_kind = match headphones {
            Some(true) => output.headphones,
            _ if needle.is_some() => true,
            _ => !output.builtin,
        };
        by_name && by_kind
    })
}

/// The probes a set of conditions needs, plus the directories to scan for downloads.
pub fn needs_of<'a>(
    conditions: impl IntoIterator<Item = &'a Condition>,
    default_download_dir: &Path,
) -> (Needs, Vec<PathBuf>) {
    let mut needs = Needs::default();
    let mut dirs = Vec::new();
    for condition in conditions {
        match &condition.kind {
            Kind::ExternalDisplay => needs.displays = true,
            Kind::UsbDevice { .. } => needs.usb = true,
            Kind::BluetoothDevice { .. } => needs.bluetooth = true,
            Kind::AppRunning { .. } => needs.apps = true,
            Kind::AppFrontmost { .. } => needs.frontmost = true,
            Kind::BatteryCharging | Kind::BatteryLevel { .. } | Kind::AcPower => {
                needs.battery = true;
            }
            Kind::IpAddress { .. } => needs.ips = true,
            Kind::Wifi { .. } => needs.wifi = true,
            Kind::Vpn { .. } => needs.vpn = true,
            Kind::AudioOutput { .. } => needs.audio = true,
            Kind::VolumeMounted { .. } => needs.volumes = true,
            Kind::CpuUsage { .. } => needs.cpu = true,
            Kind::Downloading { dir } => {
                needs.downloads = true;
                dirs.push(
                    dir.as_deref()
                        .map_or_else(|| default_download_dir.to_path_buf(), PathBuf::from),
                );
            }
        }
    }
    (needs, dirs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::{AudioOutput, BatteryState, Volume};
    use serde_json::json;

    fn cond(value: serde_json::Value) -> Condition {
        Condition::from_value(&value).unwrap()
    }

    fn trigger(mode: MatchMode, conditions: Vec<Condition>) -> Trigger {
        Trigger {
            id: 1,
            name: "t".into(),
            enabled: true,
            match_mode: mode,
            conditions,
            allow_display_sleep: None,
        }
    }

    fn run(conditions: Vec<Condition>, env: &Environment, now: u64) -> TriggerResult {
        Evaluator::default().trigger(
            &trigger(MatchMode::All, conditions),
            env,
            now,
            Path::new("/dl"),
        )
    }

    fn met(value: serde_json::Value, env: &Environment) -> bool {
        run(vec![cond(value)], env, 1_000_000).active
    }

    #[test]
    fn matches_apps_names_and_addresses() {
        let env = Environment {
            apps: vec!["Xcode".into(), "firefox".into()],
            frontmost: Some("Safari".into()),
            usb: vec!["Logitech Webcam C920".into()],
            ips: vec!["192.168.1.20".into(), "fd00::1".into()],
            wifi: Some("Home".into()),
            vpn: vec!["Work VPN".into()],
            ..Environment::default()
        };
        assert!(met(
            json!({"type": "app_running", "app": "xcode.app"}),
            &env
        ));
        assert!(!met(json!({"type": "app_running", "app": "Slack"}), &env));
        assert!(met(json!({"type": "app_frontmost", "app": "safari"}), &env));
        assert!(met(json!({"type": "usb_device"}), &env));
        assert!(met(json!({"type": "usb_device", "name": "c920"}), &env));
        assert!(!met(
            json!({"type": "usb_device", "name": "keyboard"}),
            &env
        ));
        assert!(met(
            json!({"type": "ip_address", "address": "192.168.1.*"}),
            &env
        ));
        assert!(!met(json!({"type": "ip_address", "address": "10.*"}), &env));
        assert!(met(
            json!({"type": "ip_address", "address": "FD00::1"}),
            &env
        ));
        assert!(met(json!({"type": "wifi", "ssid": "Home"}), &env));
        assert!(!met(json!({"type": "wifi", "ssid": "home"}), &env));
        assert!(met(json!({"type": "vpn", "name": "work"}), &env));
        assert!(!met(json!({"type": "bluetooth_device"}), &env));
    }

    #[test]
    fn battery_rules() {
        let on_ac_full = Environment {
            battery: Some(BatteryState {
                percent: 100.0,
                charging: false,
                ac: true,
            }),
            ..Environment::default()
        };
        assert!(met(json!({"type": "ac_power"}), &on_ac_full));
        assert!(!met(json!({"type": "battery_charging"}), &on_ac_full));
        assert!(met(
            json!({"type": "battery_level", "above": 80}),
            &on_ac_full
        ));
        assert!(!met(
            json!({"type": "battery_level", "below": 50}),
            &on_ac_full
        ));

        let desktop = Environment::default();
        assert!(met(json!({"type": "ac_power"}), &desktop));
        assert!(!met(json!({"type": "battery_level", "above": 1}), &desktop));
        assert!(met(
            json!({"type": "ac_power", "negate": true}),
            &Environment {
                battery: Some(BatteryState::default()),
                ..Environment::default()
            }
        ));
    }

    #[test]
    fn audio_and_volumes() {
        let env = Environment {
            audio: vec![
                AudioOutput {
                    name: "MacBook Speakers".into(),
                    builtin: true,
                    active: false,
                    ..AudioOutput::default()
                },
                AudioOutput {
                    name: "AirPods".into(),
                    headphones: true,
                    active: true,
                    ..AudioOutput::default()
                },
            ],
            volumes: vec![Volume {
                name: "Backup".into(),
                path: "/Volumes/Backup".into(),
            }],
            ..Environment::default()
        };
        assert!(met(
            json!({"type": "audio_output", "headphones": true}),
            &env
        ));
        assert!(met(json!({"type": "audio_output"}), &env));
        assert!(!met(
            json!({"type": "audio_output", "name": "speakers"}),
            &env
        ));
        assert!(met(
            json!({"type": "volume_mounted", "volume": "backup"}),
            &env
        ));
        assert!(met(
            json!({"type": "volume_mounted", "volume": "/Volumes/Backup/"}),
            &env
        ));
        assert!(!met(
            json!({"type": "volume_mounted", "volume": "Other"}),
            &env
        ));
    }

    #[test]
    fn unsupported_fields_are_errors_not_false_positives() {
        let mut env = Environment::default();
        env.unsupported
            .insert("wifi".into(), "not supported".into());
        let result = run(
            vec![cond(json!({"type": "wifi", "ssid": "x", "negate": true}))],
            &env,
            0,
        );
        assert!(!result.active);
        assert_eq!(result.error.as_deref(), Some("wifi: not supported"));
    }

    #[test]
    fn match_any_versus_all() {
        let env = Environment {
            apps: vec!["a".into()],
            ..Environment::default()
        };
        let conditions = vec![
            cond(json!({"type": "app_running", "app": "a"})),
            cond(json!({"type": "app_running", "app": "b"})),
        ];
        let mut ev = Evaluator::default();
        let all = trigger(MatchMode::All, conditions.clone());
        let any = trigger(MatchMode::Any, conditions);
        assert!(!ev.trigger(&all, &env, 0, Path::new("/dl")).active);
        assert!(ev.trigger(&any, &env, 0, Path::new("/dl")).active);
    }

    #[test]
    fn cpu_must_stay_high_for_the_hold_time() {
        let hot = Environment {
            cpu_percent: 90.0,
            ..Environment::default()
        };
        let cool = Environment {
            cpu_percent: 10.0,
            ..Environment::default()
        };
        let t = trigger(
            MatchMode::All,
            vec![cond(
                json!({"type": "cpu_usage", "above": 80, "for_secs": 10}),
            )],
        );
        let mut ev = Evaluator::default();
        let dir = Path::new("/dl");
        assert!(!ev.trigger(&t, &hot, 0, dir).active);
        assert!(!ev.trigger(&t, &hot, 9_000, dir).active);
        assert!(ev.trigger(&t, &hot, 10_000, dir).active);
        assert!(!ev.trigger(&t, &cool, 11_000, dir).active);
        assert!(!ev.trigger(&t, &hot, 12_000, dir).active);
    }

    #[test]
    fn downloads_are_live_only_when_recently_modified() {
        let mut env = Environment::default();
        env.download_activity_ms.insert("/dl".into(), 100_000);
        let c = vec![cond(json!({"type": "downloading"}))];
        assert!(run(c.clone(), &env, 100_000 + DOWNLOAD_QUIET_MS).active);
        assert!(!run(c, &env, 100_000 + DOWNLOAD_QUIET_MS + 1).active);
    }

    #[test]
    fn needs_follow_the_conditions() {
        let conditions = [
            cond(json!({"type": "wifi", "ssid": "x"})),
            cond(json!({"type": "downloading"})),
        ];
        let (needs, dirs) = needs_of(&conditions, Path::new("/dl"));
        assert!(needs.wifi && needs.downloads && !needs.usb);
        assert_eq!(dirs, vec![PathBuf::from("/dl")]);
    }
}
