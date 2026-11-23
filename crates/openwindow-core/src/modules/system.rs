//! `processes.*`, `ports.find|kill_port`, `stats.history|sensors` and `alerts.*`.
//!
//! `stats.snapshot`, `ports.list` and `ports.kill` stay in `service.rs`.

use super::Module;
use openwindow_ports::process::Priority;
use openwindow_stats::{
    processes::DEFAULT_LIMIT, Monitor, ProcessLister, Rule, SortKey, SysinfoSource, SystemClock,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const DEFAULT_HISTORY_SECS: u64 = 300;

pub struct System {
    monitor: Monitor,
    processes: Mutex<ProcessLister>,
}

impl System {
    pub fn new() -> Self {
        let rules = openwindow_config::data_dir().join("alerts.json");
        let monitor = Monitor::new(Arc::new(SystemClock), Some(rules));
        monitor.start(Box::new(SysinfoSource::new()), SAMPLE_INTERVAL);
        Self {
            monitor,
            processes: Mutex::new(ProcessLister::new()),
        }
    }
}

impl Default for System {
    fn default() -> Self {
        Self::new()
    }
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn required_uint<T: TryFrom<u64>>(params: &Value, key: &str) -> Result<T, String> {
    params
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|v| T::try_from(v).ok())
        .ok_or_else(|| format!("params.{key} must be a non-negative integer"))
}

fn optional_uint(params: &Value, key: &str) -> Result<Option<u64>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("params.{key} must be a non-negative integer")),
    }
}

fn optional_bool(params: &Value, key: &str) -> Result<bool, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| format!("params.{key} must be a boolean")),
    }
}

fn optional_str<'a>(params: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(Some)
            .ok_or_else(|| format!("params.{key} must be a string")),
    }
}

impl System {
    fn processes_list(&self, params: &Value) -> Result<Value, String> {
        let sort = match optional_str(params, "sort")? {
            None => SortKey::default(),
            Some(name) => SortKey::parse(name)
                .ok_or_else(|| format!("unknown sort: {name} (cpu, memory, pid, name)"))?,
        };
        let limit = optional_uint(params, "limit")?
            .map_or(DEFAULT_LIMIT, |l| usize::try_from(l).unwrap_or(usize::MAX));
        let filter = optional_str(params, "filter")?;
        let mut lister = self.processes.lock().map_err(|e| e.to_string())?;
        to_value(&lister.list(sort, limit, filter))
    }

    fn history(&self, params: &Value) -> Result<Value, String> {
        let seconds = optional_uint(params, "seconds")?.unwrap_or(DEFAULT_HISTORY_SECS);
        to_value(&self.monitor.history(seconds))
    }

    fn alerts_set(&self, params: &Value) -> Result<Value, String> {
        let rules = params
            .get("rules")
            .cloned()
            .ok_or("params.rules must be an array")?;
        let rules: Vec<Rule> =
            serde_json::from_value(rules).map_err(|e| format!("invalid params.rules: {e}"))?;
        self.monitor.set_rules(rules).map_err(|e| e.to_string())?;
        to_value(&self.monitor.alerts())
    }
}

impl Module for System {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        Some(match method {
            "processes.list" => self.processes_list(params),
            "processes.kill" => (|| {
                let pid = required_uint::<u32>(params, "pid")?;
                openwindow_ports::process::kill(pid, optional_bool(params, "force")?)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            })(),
            "processes.set_priority" => (|| {
                let pid = required_uint::<u32>(params, "pid")?;
                let name = optional_str(params, "priority")?
                    .ok_or("params.priority must be one of low, normal, high")?;
                let priority = Priority::parse(name)
                    .ok_or_else(|| format!("unknown priority: {name} (low, normal, high)"))?;
                openwindow_ports::process::set_priority(pid, priority)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            })(),
            "ports.find" => (|| {
                let port = required_uint::<u16>(params, "port")?;
                to_value(&openwindow_ports::find(port).map_err(|e| e.to_string())?)
            })(),
            "ports.kill_port" => (|| {
                let port = required_uint::<u16>(params, "port")?;
                let killed = openwindow_ports::kill_port(port, optional_bool(params, "force")?)
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "killed": killed }))
            })(),
            "stats.history" => self.history(params),
            "stats.sensors" => to_value(&openwindow_stats::sensors::read()),
            "alerts.set" => self.alerts_set(params),
            "alerts.list" => to_value(&self.monitor.alerts()),
            _ => return None,
        })
    }

    fn shutdown(&self) {
        self.monitor.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(method: &str, params: Value) -> Result<Value, String> {
        System::new().handle(method, &params).unwrap()
    }

    #[test]
    fn unknown_methods_fall_through() {
        assert!(System::new()
            .handle("tiling.status", &Value::Null)
            .is_none());
        assert!(System::new()
            .handle("stats.snapshot", &Value::Null)
            .is_none());
    }

    #[test]
    fn validates_params() {
        assert!(call("processes.kill", json!({}))
            .unwrap_err()
            .contains("params.pid"));
        assert!(call("processes.kill", json!({"pid": 1, "force": "yes"}))
            .unwrap_err()
            .contains("params.force"));
        assert!(call("processes.list", json!({"sort": "color"}))
            .unwrap_err()
            .contains("unknown sort"));
        assert!(call(
            "processes.set_priority",
            json!({"pid": 2, "priority": "max"})
        )
        .unwrap_err()
        .contains("unknown priority"));
        assert!(call("ports.find", json!({"port": 70000}))
            .unwrap_err()
            .contains("params.port"));
        assert!(call("alerts.set", json!({}))
            .unwrap_err()
            .contains("params.rules"));
    }

    #[test]
    fn protected_pids_are_refused() {
        for pid in [0u32, 1, std::process::id()] {
            let err = call("processes.kill", json!({"pid": pid, "force": true})).unwrap_err();
            assert!(err.contains("refusing"), "{err}");
        }
    }

    #[test]
    fn processes_list_includes_this_process_and_hides_command_lines() {
        let list = call("processes.list", json!({"sort": "pid", "limit": 100000})).unwrap();
        let me = list
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["pid"] == json!(std::process::id()))
            .unwrap();
        for key in [
            "pid",
            "parent_pid",
            "name",
            "cpu_percent",
            "memory",
            "status",
            "user",
        ] {
            assert!(me.get(key).is_some(), "missing {key}");
        }
        assert!(me.get("cmd").is_none());
    }

    #[test]
    fn history_and_sensors_have_contract_shapes() {
        let history = call("stats.history", json!({"seconds": 60})).unwrap();
        assert!(history.is_array());
        let sensors = call("stats.sensors", Value::Null).unwrap();
        assert!(sensors["temperatures"].is_array());
        assert!(sensors["gpus"].is_array());
        assert!(sensors.get("battery").is_some());
    }

    #[test]
    fn alerts_list_has_contract_shape() {
        let v = call("alerts.list", Value::Null).unwrap();
        assert!(v["rules"].is_array() && v["active"].is_array() && v["history"].is_array());
    }
}
