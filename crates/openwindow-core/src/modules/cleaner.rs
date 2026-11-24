//! `clean.scan`, `clean.run` and `disk.analyze`: glue over `openwindow-cleaner`.

use super::Module;
use openwindow_cleaner::{Group, Options};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;

const DEFAULT_ENTRY_LIMIT: u64 = 30;
const MAX_ENTRY_LIMIT: u64 = 500;

pub struct Cleaner {
    log: PathBuf,
}

impl Cleaner {
    pub fn new() -> Self {
        Self {
            log: openwindow_config::data_dir().join("cleaner.log"),
        }
    }
}

impl Default for Cleaner {
    fn default() -> Self {
        Self::new()
    }
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn string_list(params: &Value, key: &str) -> Result<Vec<String>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("params.{key} must be an array of strings"))
            })
            .collect(),
        Some(_) => Err(format!("params.{key} must be an array of strings")),
    }
}

fn options(params: &Value) -> Result<Options, String> {
    let mut options = Options::default();
    for name in string_list(params, "groups")? {
        options.groups.push(Group::parse(&name).ok_or_else(|| {
            format!("unknown group: {name} (system, browser, developer, project, installer)")
        })?);
    }
    for root in string_list(params, "roots")? {
        let path = PathBuf::from(root);
        if !path.is_absolute() {
            return Err("params.roots must be absolute paths".into());
        }
        options.roots.push(path);
    }
    match params.get("min_age_days") {
        None | Some(Value::Null) => {}
        Some(v) => {
            options.min_age_days = v
                .as_u64()
                .ok_or("params.min_age_days must be a non-negative integer")?;
        }
    }
    Ok(options)
}

fn analyze(params: &Value) -> Result<Value, String> {
    let path = match params.get("path") {
        None | Some(Value::Null) => {
            openwindow_cleaner::Locations::from_env()
                .map_err(|e| e.to_string())?
                .home
        }
        Some(v) => {
            let path = PathBuf::from(v.as_str().ok_or("params.path must be a string")?);
            if !path.is_absolute() {
                return Err("params.path must be an absolute path".into());
            }
            path
        }
    };
    let limit = match params.get("limit") {
        None | Some(Value::Null) => DEFAULT_ENTRY_LIMIT,
        Some(v) => v
            .as_u64()
            .ok_or("params.limit must be a non-negative integer")?,
    }
    .min(MAX_ENTRY_LIMIT);
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    to_value(&openwindow_cleaner::analyze(&path, limit).map_err(|e| e.to_string())?)
}

impl Module for Cleaner {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        Some(match method {
            "clean.scan" => options(params)
                .and_then(|o| to_value(&openwindow_cleaner::scan(&o).map_err(|e| e.to_string())?)),
            "clean.run" => (|| {
                let ids = string_list(params, "ids")?;
                if ids.is_empty() {
                    return Err("params.ids must list at least one item id from clean.scan".into());
                }
                // Safe by default: only an explicit `false` deletes anything.
                let dry_run = match params.get("dry_run") {
                    None | Some(Value::Null) => true,
                    Some(v) => v.as_bool().ok_or("params.dry_run must be a boolean")?,
                };
                let report =
                    openwindow_cleaner::run(&options(params)?, &ids, dry_run, Some(&self.log))
                        .map_err(|e| e.to_string())?;
                to_value(&report)
            })(),
            "disk.analyze" => analyze(params),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(method: &str, params: Value) -> Result<Value, String> {
        Cleaner::new().handle(method, &params).unwrap()
    }

    #[test]
    fn other_namespaces_fall_through() {
        assert!(Cleaner::new().handle("ports.list", &Value::Null).is_none());
    }

    #[test]
    fn validates_params() {
        assert!(call("clean.scan", json!({"groups": ["junk"]}))
            .unwrap_err()
            .contains("unknown group"));
        assert!(call("clean.scan", json!({"roots": ["relative"]}))
            .unwrap_err()
            .contains("absolute"));
        assert!(call("clean.run", json!({}))
            .unwrap_err()
            .contains("params.ids"));
        assert!(call("clean.run", json!({"ids": ["x"], "dry_run": "no"}))
            .unwrap_err()
            .contains("params.dry_run"));
        assert!(call("disk.analyze", json!({"path": "rel"}))
            .unwrap_err()
            .contains("absolute"));
    }

    #[test]
    fn run_defaults_to_dry_run() {
        let report = call("clean.run", json!({"ids": ["no-such-item"]})).unwrap();
        assert_eq!(report["dry_run"], json!(true));
        assert_eq!(report["unknown"], json!(["no-such-item"]));
    }

    #[test]
    fn analyze_reports_a_directory() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), vec![1u8; 8192]).unwrap();
        let result = call("disk.analyze", json!({"path": dir.path()})).unwrap();
        assert_eq!(result["files"], json!(1));
        assert_eq!(result["entries"][0]["name"], json!("a"));
    }
}
