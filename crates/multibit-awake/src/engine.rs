//! Decides, from the clock and the machine state, whether the machine must be kept awake.
//! No I/O: the service feeds it an [`Environment`] and applies the [`Decision`].

use crate::env::{Environment, Needs};
use crate::eval::{needs_of, same_app, Evaluator, DOWNLOAD_QUIET_MS};
use crate::spec::{Mode, SessionSpec, Settings, Trigger};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ManualSession {
    /// `Until` sessions are stored resolved (`until_ms` set, `local_time` dropped).
    pub spec: SessionSpec,
    pub started_ms: u64,
    pub ends_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    User,
    Expired,
    AppExited,
    DownloadFinished,
    LowBattery,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EndInfo {
    pub reason: EndReason,
    pub at_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TriggerState {
    pub id: u64,
    pub active: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Decision {
    pub keep_awake: bool,
    /// Keep the display on too (some active source does not allow display sleep).
    pub display: bool,
    pub triggers: Vec<TriggerState>,
    /// The configured low-battery threshold is crossed: triggers are held off.
    pub low_battery: bool,
}

#[derive(Debug, Default)]
pub struct Engine {
    manual: Option<ManualSession>,
    last_end: Option<EndInfo>,
    evaluator: Evaluator,
}

impl Engine {
    pub fn manual(&self) -> Option<&ManualSession> {
        self.manual.as_ref()
    }

    pub fn last_end(&self) -> Option<&EndInfo> {
        self.last_end.as_ref()
    }

    /// Begin (or replace) the manual session. `spec` must already be resolved: an `Until`
    /// spec carries `until_ms`.
    pub fn start(&mut self, spec: SessionSpec, now_ms: u64) {
        let ends_ms = match &spec.mode {
            Mode::Duration { seconds } => Some(now_ms.saturating_add(seconds.saturating_mul(1000))),
            Mode::Until { until_ms, .. } => *until_ms,
            _ => None,
        };
        self.manual = Some(ManualSession {
            spec,
            started_ms: now_ms,
            ends_ms,
        });
    }

    pub fn end(&mut self, reason: EndReason, now_ms: u64, detail: Option<String>) {
        if self.manual.take().is_some() {
            self.last_end = Some(EndInfo {
                reason,
                at_ms: now_ms,
                detail,
            });
        }
    }

    /// Probes needed this tick, and the directories to scan for partial downloads.
    pub fn needs(
        &self,
        triggers: &[Trigger],
        settings: &Settings,
        default_dir: &Path,
    ) -> (Needs, Vec<PathBuf>) {
        let (mut needs, mut dirs) = needs_of(
            triggers
                .iter()
                .filter(|t| t.enabled)
                .flat_map(|t| &t.conditions),
            default_dir,
        );
        if settings.end_on_low_battery_pct.is_some() {
            needs.battery = true;
        }
        if let Some(session) = &self.manual {
            if session.spec.end_on_low_battery_pct.is_some() {
                needs.battery = true;
            }
            match &session.spec.mode {
                Mode::WhileApp { .. } => needs.apps = true,
                Mode::WhileDownload { dir } => {
                    needs.downloads = true;
                    dirs.push(
                        dir.as_deref()
                            .map_or_else(|| default_dir.to_path_buf(), PathBuf::from),
                    );
                }
                _ => {}
            }
        }
        dirs.sort();
        dirs.dedup();
        (needs, dirs)
    }

    pub fn tick(
        &mut self,
        now_ms: u64,
        env: &Environment,
        triggers: &[Trigger],
        settings: &Settings,
        default_dir: &Path,
    ) -> Decision {
        self.end_manual_if_done(now_ms, env, settings, default_dir);

        let low_battery = settings
            .end_on_low_battery_pct
            .is_some_and(|pct| battery_low(env, pct));
        self.evaluator
            .retain_triggers(|id| triggers.iter().any(|t| t.id == id && t.enabled));
        let mut states = Vec::with_capacity(triggers.len());
        let mut display = false;
        let mut keep_awake = false;
        for trigger in triggers {
            let (active, error) = if trigger.enabled && !low_battery {
                let r = self.evaluator.trigger(trigger, env, now_ms, default_dir);
                (r.active, r.error)
            } else {
                (false, None)
            };
            if active {
                keep_awake = true;
                display |= !trigger
                    .allow_display_sleep
                    .unwrap_or(settings.allow_display_sleep);
            }
            states.push(TriggerState {
                id: trigger.id,
                active,
                error,
            });
        }
        if let Some(session) = &self.manual {
            keep_awake = true;
            display |= !session
                .spec
                .allow_display_sleep
                .unwrap_or(settings.allow_display_sleep);
        }
        Decision {
            keep_awake,
            display: keep_awake && display,
            triggers: states,
            low_battery,
        }
    }

    fn end_manual_if_done(
        &mut self,
        now_ms: u64,
        env: &Environment,
        settings: &Settings,
        default_dir: &Path,
    ) {
        let Some(session) = &self.manual else {
            return;
        };
        let reason = ended(session, now_ms, env, settings, default_dir);
        if let Some((reason, detail)) = reason {
            self.end(reason, now_ms, detail);
        }
    }
}

fn ended(
    session: &ManualSession,
    now_ms: u64,
    env: &Environment,
    settings: &Settings,
    default_dir: &Path,
) -> Option<(EndReason, Option<String>)> {
    if session.ends_ms.is_some_and(|end| now_ms >= end) {
        return Some((EndReason::Expired, None));
    }
    let threshold = session
        .spec
        .end_on_low_battery_pct
        .or(settings.end_on_low_battery_pct);
    if let (Some(pct), Some(battery)) = (threshold, &env.battery) {
        if battery_low(env, pct) {
            return Some((
                EndReason::LowBattery,
                Some(format!("battery at {:.0}%", battery.percent)),
            ));
        }
    }
    match &session.spec.mode {
        Mode::WhileApp { app } if !env.unsupported.contains_key("apps") => {
            if !env.apps.iter().any(|a| same_app(a, app)) {
                return Some((EndReason::AppExited, Some(app.clone())));
            }
        }
        Mode::WhileDownload { dir } if !env.unsupported.contains_key("downloads") => {
            let dir = dir
                .as_deref()
                .map_or_else(|| default_dir.to_path_buf(), PathBuf::from);
            let last_activity = env
                .download_activity_ms
                .get(&dir.display().to_string())
                .copied()
                .unwrap_or(0)
                .max(session.started_ms);
            if now_ms.saturating_sub(last_activity) > DOWNLOAD_QUIET_MS {
                return Some((EndReason::DownloadFinished, None));
            }
        }
        _ => {}
    }
    None
}

/// Discharging at or below `pct`. A machine on AC or without a battery is never low.
fn battery_low(env: &Environment, pct: u8) -> bool {
    env.battery
        .as_ref()
        .is_some_and(|b| !b.ac && !b.charging && b.percent <= f32::from(pct))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::BatteryState;
    use crate::spec::{Condition, MatchMode};
    use serde_json::json;

    const DIR: &str = "/dl";

    fn spec(value: serde_json::Value) -> SessionSpec {
        SessionSpec::from_value(&value).unwrap()
    }

    fn tick(
        engine: &mut Engine,
        now: u64,
        env: &Environment,
        triggers: &[Trigger],
        s: &Settings,
    ) -> Decision {
        engine.tick(now, env, triggers, s, Path::new(DIR))
    }

    fn app_trigger(id: u64, app: &str) -> Trigger {
        Trigger {
            id,
            name: app.into(),
            enabled: true,
            match_mode: MatchMode::All,
            conditions: vec![
                Condition::from_value(&json!({"type": "app_running", "app": app})).unwrap(),
            ],
            allow_display_sleep: None,
        }
    }

    fn battery(percent: f32, ac: bool, charging: bool) -> Environment {
        Environment {
            battery: Some(BatteryState {
                percent,
                charging,
                ac,
            }),
            ..Environment::default()
        }
    }

    #[test]
    fn duration_session_expires_exactly_at_its_end() {
        let mut e = Engine::default();
        let s = Settings::default();
        e.start(spec(json!({"mode": "duration", "seconds": 60})), 1_000);
        let env = Environment::default();
        assert!(tick(&mut e, 60_999, &env, &[], &s).keep_awake);
        let d = tick(&mut e, 61_000, &env, &[], &s);
        assert!(!d.keep_awake);
        assert_eq!(e.last_end().map(|i| i.reason), Some(EndReason::Expired));
        assert!(e.manual().is_none());
    }

    #[test]
    fn until_session_uses_the_resolved_time() {
        let mut e = Engine::default();
        e.start(spec(json!({"mode": "until", "until_ms": 5_000})), 0);
        assert_eq!(e.manual().and_then(|m| m.ends_ms), Some(5_000));
    }

    #[test]
    fn indefinite_session_never_expires_and_user_end_is_recorded() {
        let mut e = Engine::default();
        let s = Settings::default();
        e.start(SessionSpec::indefinite(), 0);
        assert!(tick(&mut e, u64::MAX / 2, &Environment::default(), &[], &s).keep_awake);
        e.end(EndReason::User, 9, None);
        assert_eq!(
            e.last_end().map(|i| (i.reason, i.at_ms)),
            Some((EndReason::User, 9))
        );
        e.end(EndReason::Expired, 10, None);
        assert_eq!(e.last_end().map(|i| i.at_ms), Some(9));
    }

    #[test]
    fn while_app_ends_when_the_app_quits() {
        let mut e = Engine::default();
        let s = Settings::default();
        e.start(spec(json!({"mode": "while_app", "app": "Xcode"})), 0);
        let running = Environment {
            apps: vec!["Xcode".into()],
            ..Environment::default()
        };
        assert!(tick(&mut e, 1, &running, &[], &s).keep_awake);
        assert!(!tick(&mut e, 2, &Environment::default(), &[], &s).keep_awake);
        assert_eq!(e.last_end().map(|i| i.reason), Some(EndReason::AppExited));
    }

    #[test]
    fn while_app_survives_an_unsupported_probe() {
        let mut e = Engine::default();
        let mut env = Environment::default();
        env.unsupported.insert("apps".into(), "no".into());
        e.start(spec(json!({"mode": "while_app", "app": "Xcode"})), 0);
        assert!(tick(&mut e, 1, &env, &[], &Settings::default()).keep_awake);
    }

    #[test]
    fn while_download_has_a_grace_period_then_follows_activity() {
        let mut e = Engine::default();
        let s = Settings::default();
        e.start(spec(json!({"mode": "while_download"})), 100_000);
        let none = Environment::default();
        assert!(tick(&mut e, 100_000 + DOWNLOAD_QUIET_MS, &none, &[], &s).keep_awake);

        let mut active = Environment::default();
        active.download_activity_ms.insert(DIR.into(), 200_000);
        assert!(tick(&mut e, 200_000 + DOWNLOAD_QUIET_MS, &active, &[], &s).keep_awake);
        assert!(!tick(&mut e, 200_000 + DOWNLOAD_QUIET_MS + 1, &active, &[], &s).keep_awake);
        assert_eq!(
            e.last_end().map(|i| i.reason),
            Some(EndReason::DownloadFinished)
        );
    }

    #[test]
    fn low_battery_ends_sessions_only_while_discharging() {
        let mut e = Engine::default();
        let s = Settings {
            end_on_low_battery_pct: Some(20),
            ..Settings::default()
        };
        e.start(SessionSpec::indefinite(), 0);
        assert!(tick(&mut e, 1, &battery(15.0, true, false), &[], &s).keep_awake);
        assert!(tick(&mut e, 2, &battery(15.0, false, true), &[], &s).keep_awake);
        assert!(tick(&mut e, 3, &battery(21.0, false, false), &[], &s).keep_awake);
        let d = tick(&mut e, 4, &battery(20.0, false, false), &[], &s);
        assert!(!d.keep_awake && d.low_battery);
        assert_eq!(e.last_end().map(|i| i.reason), Some(EndReason::LowBattery));
    }

    #[test]
    fn a_session_threshold_overrides_the_setting() {
        let mut e = Engine::default();
        let s = Settings {
            end_on_low_battery_pct: Some(5),
            ..Settings::default()
        };
        e.start(
            spec(json!({"mode": "indefinite", "end_on_low_battery_pct": 50})),
            0,
        );
        assert!(!tick(&mut e, 1, &battery(40.0, false, false), &[], &s).keep_awake);
    }

    #[test]
    fn low_battery_also_holds_triggers_off() {
        let mut e = Engine::default();
        let s = Settings {
            end_on_low_battery_pct: Some(20),
            ..Settings::default()
        };
        let mut env = battery(10.0, false, false);
        env.apps = vec!["Xcode".into()];
        let d = tick(&mut e, 0, &env, &[app_trigger(1, "Xcode")], &s);
        assert!(!d.keep_awake);
        assert!(!d.triggers[0].active);
    }

    #[test]
    fn triggers_hold_the_machine_awake_without_a_session() {
        let mut e = Engine::default();
        let s = Settings::default();
        let triggers = [app_trigger(1, "Xcode"), app_trigger(2, "Slack")];
        let env = Environment {
            apps: vec!["Slack".into()],
            ..Environment::default()
        };
        let d = tick(&mut e, 0, &env, &triggers, &s);
        assert!(d.keep_awake && d.display);
        assert_eq!(
            d.triggers
                .iter()
                .map(|t| (t.id, t.active))
                .collect::<Vec<_>>(),
            vec![(1, false), (2, true)]
        );
        let mut off = triggers.clone();
        off[1].enabled = false;
        assert!(!tick(&mut e, 1, &env, &off, &s).keep_awake);
    }

    #[test]
    fn display_follows_the_most_demanding_source() {
        let mut e = Engine::default();
        let s = Settings {
            allow_display_sleep: true,
            ..Settings::default()
        };
        e.start(SessionSpec::indefinite(), 0);
        let env = Environment {
            apps: vec!["Xcode".into()],
            ..Environment::default()
        };
        assert!(!tick(&mut e, 0, &env, &[], &s).display);
        let mut t = app_trigger(1, "Xcode");
        t.allow_display_sleep = Some(false);
        let d = tick(&mut e, 1, &env, &[t], &s);
        assert!(d.keep_awake && d.display);
        e.start(
            spec(json!({"mode": "indefinite", "allow_display_sleep": false})),
            2,
        );
        assert!(tick(&mut e, 3, &env, &[], &s).display);
    }

    #[test]
    fn needs_cover_triggers_and_session_mode() {
        let mut e = Engine::default();
        let mut s = Settings::default();
        let (needs, _) = e.needs(&[], &s, Path::new(DIR));
        assert_eq!(needs, Needs::default());
        s.end_on_low_battery_pct = Some(10);
        e.start(spec(json!({"mode": "while_download"})), 0);
        let (needs, dirs) = e.needs(&[app_trigger(1, "x")], &s, Path::new(DIR));
        assert!(needs.battery && needs.downloads && needs.apps);
        assert_eq!(dirs, vec![PathBuf::from(DIR)]);
    }
}
