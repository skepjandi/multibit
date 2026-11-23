//! Threshold alert rules evaluated over the sampler's data.

use crate::history::Sample;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const HISTORY_LIMIT: usize = 500;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Metric {
    Cpu,
    Memory,
    /// Used percentage of the fullest disk.
    Disk,
    /// Hottest sensor, °C.
    Temperature,
}

impl Metric {
    /// Current value of the metric; `None` when the sample does not carry it.
    pub fn value(self, sample: &Sample) -> Option<f64> {
        match self {
            Metric::Cpu => Some(f64::from(sample.cpu)),
            Metric::Memory => (sample.memory_total > 0)
                .then(|| sample.memory_used as f64 / sample.memory_total as f64 * 100.0),
            Metric::Disk => sample.disk_used_percent.map(f64::from),
            Metric::Temperature => sample.temperature.map(f64::from),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    pub id: String,
    pub metric: Metric,
    pub above: f64,
    pub for_secs: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ActiveAlert {
    pub rule_id: String,
    pub since: u64,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HistoryEntry {
    pub rule_id: String,
    pub started: u64,
    pub ended: Option<u64>,
    pub peak: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AlertsView {
    pub rules: Vec<Rule>,
    pub active: Vec<ActiveAlert>,
    pub history: Vec<HistoryEntry>,
}

#[derive(Debug, thiserror::Error)]
pub enum AlertError {
    #[error("rule id must not be empty")]
    EmptyId,
    #[error("duplicate rule id: {0}")]
    DuplicateId(String),
    #[error("rule {0}: threshold must be a finite number")]
    BadThreshold(String),
    #[error("could not save alert rules: {0}")]
    Save(String),
}

#[derive(Debug, Default)]
struct RuleState {
    /// When the value first exceeded the threshold in the current streak.
    exceeding_since: Option<u64>,
    peak: f64,
    value: f64,
    /// Index into `history` of the open entry while the alert is active.
    open_entry: Option<usize>,
}

#[derive(Debug, Default)]
pub struct AlertEngine {
    rules: Vec<Rule>,
    state: HashMap<String, RuleState>,
    history: Vec<HistoryEntry>,
}

impl AlertEngine {
    pub fn new(rules: Vec<Rule>) -> Self {
        Self {
            rules,
            ..Self::default()
        }
    }

    pub fn validate(rules: &[Rule]) -> Result<(), AlertError> {
        let mut seen = HashSet::new();
        for rule in rules {
            if rule.id.is_empty() {
                return Err(AlertError::EmptyId);
            }
            if !rule.above.is_finite() {
                return Err(AlertError::BadThreshold(rule.id.clone()));
            }
            if !seen.insert(rule.id.as_str()) {
                return Err(AlertError::DuplicateId(rule.id.clone()));
            }
        }
        Ok(())
    }

    /// Replace the rule set. Open alerts of removed or changed rules are closed at `now`.
    pub fn set_rules(&mut self, rules: Vec<Rule>, now: u64) -> Result<(), AlertError> {
        Self::validate(&rules)?;
        let keep: HashSet<&str> = rules
            .iter()
            .filter(|r| self.rules.contains(r))
            .map(|r| r.id.as_str())
            .collect();
        let dropped: Vec<String> = self
            .state
            .keys()
            .filter(|id| !keep.contains(id.as_str()))
            .cloned()
            .collect();
        for id in dropped {
            if let Some(state) = self.state.remove(&id) {
                if let Some(index) = state.open_entry {
                    self.history[index].ended = Some(now);
                }
            }
        }
        self.rules = rules;
        Ok(())
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn evaluate(&mut self, now: u64, sample: &Sample) {
        for rule in &self.rules {
            let state = self.state.entry(rule.id.clone()).or_default();
            let value = rule.metric.value(sample);
            match value.filter(|v| *v > rule.above) {
                Some(value) => {
                    let since = *state.exceeding_since.get_or_insert(now);
                    state.peak = if state.peak < value {
                        value
                    } else {
                        state.peak
                    };
                    state.value = value;
                    match state.open_entry {
                        Some(index) => self.history[index].peak = state.peak,
                        None if now.saturating_sub(since) >= rule.for_secs => {
                            state.open_entry = Some(self.history.len());
                            self.history.push(HistoryEntry {
                                rule_id: rule.id.clone(),
                                started: since,
                                ended: None,
                                peak: state.peak,
                            });
                        }
                        None => {}
                    }
                }
                None => {
                    if let Some(index) = state.open_entry.take() {
                        self.history[index].ended = Some(now);
                    }
                    state.exceeding_since = None;
                    state.peak = 0.0;
                    state.value = value.unwrap_or(0.0);
                }
            }
        }
        self.trim_history();
    }

    fn trim_history(&mut self) {
        let excess = self.history.len().saturating_sub(HISTORY_LIMIT);
        if excess == 0 {
            return;
        }
        self.history.drain(..excess);
        for state in self.state.values_mut() {
            state.open_entry = state.open_entry.and_then(|i| i.checked_sub(excess));
        }
    }

    pub fn view(&self) -> AlertsView {
        let active = self
            .rules
            .iter()
            .filter_map(|rule| {
                let state = self.state.get(&rule.id)?;
                let index = state.open_entry?;
                Some(ActiveAlert {
                    rule_id: rule.id.clone(),
                    since: self.history[index].started,
                    value: state.value,
                })
            })
            .collect();
        AlertsView {
            rules: self.rules.clone(),
            active,
            history: self.history.clone(),
        }
    }
}

/// Rules saved by [`save_rules`]; an absent or unreadable file yields no rules.
pub fn load_rules(path: &Path) -> Vec<Rule> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<Rule>>(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_rules(path: &Path, rules: &[Rule]) -> Result<(), AlertError> {
    let save = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_vec_pretty(rules).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    };
    save().map_err(|e| AlertError::Save(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: u64, cpu: f32) -> Sample {
        Sample {
            t,
            cpu,
            memory_used: 50,
            memory_total: 100,
            net_rx_per_sec: 0,
            net_tx_per_sec: 0,
            disk_read_per_sec: None,
            disk_write_per_sec: None,
            disk_used_percent: None,
            temperature: None,
        }
    }

    fn cpu_rule(for_secs: u64) -> Rule {
        Rule {
            id: "hot".into(),
            metric: Metric::Cpu,
            above: 80.0,
            for_secs,
        }
    }

    #[test]
    fn activates_only_after_sustained_duration_and_records_peak() {
        let mut e = AlertEngine::new(vec![cpu_rule(3)]);
        e.evaluate(10, &sample(10, 90.0));
        e.evaluate(11, &sample(11, 95.0));
        e.evaluate(12, &sample(12, 85.0));
        assert!(e.view().active.is_empty());
        e.evaluate(13, &sample(13, 85.0));
        let view = e.view();
        assert_eq!(view.active.len(), 1);
        assert_eq!(view.active[0].since, 10);
        assert_eq!(view.history[0].peak, 95.0);
        e.evaluate(14, &sample(14, 99.0));
        e.evaluate(15, &sample(15, 10.0));
        let view = e.view();
        assert!(view.active.is_empty());
        assert_eq!(
            view.history,
            vec![HistoryEntry {
                rule_id: "hot".into(),
                started: 10,
                ended: Some(15),
                peak: 99.0
            }]
        );
    }

    #[test]
    fn dip_below_threshold_resets_the_streak() {
        let mut e = AlertEngine::new(vec![cpu_rule(2)]);
        e.evaluate(0, &sample(0, 90.0));
        e.evaluate(1, &sample(1, 10.0));
        e.evaluate(2, &sample(2, 90.0));
        e.evaluate(3, &sample(3, 90.0));
        assert!(e.view().active.is_empty());
        e.evaluate(4, &sample(4, 90.0));
        assert_eq!(e.view().active[0].since, 2);
    }

    #[test]
    fn zero_duration_fires_immediately_and_threshold_is_exclusive() {
        let mut e = AlertEngine::new(vec![cpu_rule(0)]);
        e.evaluate(0, &sample(0, 80.0));
        assert!(e.view().active.is_empty());
        e.evaluate(1, &sample(1, 80.5));
        assert_eq!(e.view().active.len(), 1);
    }

    #[test]
    fn missing_metric_never_fires() {
        let mut e = AlertEngine::new(vec![Rule {
            id: "t".into(),
            metric: Metric::Temperature,
            above: 1.0,
            for_secs: 0,
        }]);
        e.evaluate(0, &sample(0, 0.0));
        assert!(e.view().active.is_empty());
    }

    #[test]
    fn memory_metric_is_a_percentage() {
        let mut e = AlertEngine::new(vec![Rule {
            id: "m".into(),
            metric: Metric::Memory,
            above: 49.0,
            for_secs: 0,
        }]);
        e.evaluate(0, &sample(0, 0.0));
        assert_eq!(e.view().active[0].value, 50.0);
    }

    #[test]
    fn replacing_rules_closes_open_alerts_of_removed_rules() {
        let mut e = AlertEngine::new(vec![cpu_rule(0)]);
        e.evaluate(0, &sample(0, 90.0));
        e.set_rules(vec![], 5).unwrap();
        let view = e.view();
        assert!(view.active.is_empty());
        assert_eq!(view.history[0].ended, Some(5));
    }

    #[test]
    fn unchanged_rule_keeps_its_open_alert_across_set() {
        let mut e = AlertEngine::new(vec![cpu_rule(0)]);
        e.evaluate(0, &sample(0, 90.0));
        e.set_rules(vec![cpu_rule(0)], 5).unwrap();
        assert_eq!(e.view().active.len(), 1);
    }

    #[test]
    fn validation_rejects_bad_rules() {
        let mut dup = vec![cpu_rule(0), cpu_rule(1)];
        assert!(matches!(
            AlertEngine::validate(&dup),
            Err(AlertError::DuplicateId(_))
        ));
        dup[1].id = String::new();
        assert!(matches!(
            AlertEngine::validate(&dup),
            Err(AlertError::EmptyId)
        ));
        let mut nan = cpu_rule(0);
        nan.above = f64::NAN;
        assert!(matches!(
            AlertEngine::validate(&[nan]),
            Err(AlertError::BadThreshold(_))
        ));
    }

    #[test]
    fn rules_round_trip_through_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/alerts.json");
        assert!(load_rules(&path).is_empty());
        save_rules(&path, &[cpu_rule(7)]).unwrap();
        assert_eq!(load_rules(&path), vec![cpu_rule(7)]);
    }

    #[test]
    fn rule_json_shape() {
        let rule: Rule =
            serde_json::from_str(r#"{"id":"a","metric":"temperature","above":80.5,"for_secs":10}"#)
                .unwrap();
        assert_eq!(rule.metric, Metric::Temperature);
        assert!(serde_json::from_str::<Rule>(
            r#"{"id":"a","metric":"gpu","above":1,"for_secs":1}"#
        )
        .is_err());
    }
}
