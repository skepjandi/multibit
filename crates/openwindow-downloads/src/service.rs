//! `downloads.*` JSON methods over a [`Manager`] that owns its own tokio runtime, so a
//! synchronous host (the daemon's request handler) can use it without any async plumbing.

use crate::manager::{Config, Manager};
use crate::model::AddRequest;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::mpsc;
use std::time::Duration;
use tokio::runtime::Runtime;

const SHUTDOWN_WAIT: Duration = Duration::from_secs(12);

pub struct DownloadsService {
    /// `Err` when the state directory could not be opened; every call then reports it.
    manager: Result<Manager, String>,
    runtime: Option<Runtime>,
}

impl DownloadsService {
    /// Per-user state under the OpenWindow data directory.
    pub fn new() -> Self {
        Self::with_config(Config::for_user())
    }

    pub fn with_config(cfg: Config) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("openwindow-downloads")
            .enable_all()
            .build();
        match runtime {
            Ok(runtime) => {
                let manager =
                    Manager::open(cfg, runtime.handle().clone()).map_err(|e| e.to_string());
                Self {
                    manager,
                    runtime: Some(runtime),
                }
            }
            Err(e) => Self {
                manager: Err(format!("cannot start the download runtime: {e}")),
                runtime: None,
            },
        }
    }

    /// `None` when `method` is outside `downloads.*`.
    pub fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        let name = method.strip_prefix("downloads.")?;
        Some(self.dispatch(name, params))
    }

    fn dispatch(&self, name: &str, params: &Value) -> Result<Value, String> {
        let manager = self.manager.as_ref().map_err(Clone::clone)?;
        match name {
            "add" => {
                let request: AddRequest = parse(params)?;
                to_json(&manager.add(request).map_err(|e| e.to_string())?)
            }
            "list" => to_json(&manager.list()),
            "get" => to_json(&manager.get(&id(params)?).map_err(|e| e.to_string())?),
            "pause" => to_json(&manager.pause(&id(params)?).map_err(|e| e.to_string())?),
            "resume" => to_json(&manager.resume(&id(params)?).map_err(|e| e.to_string())?),
            "cancel" => to_json(&manager.cancel(&id(params)?).map_err(|e| e.to_string())?),
            "remove" => {
                let id = id(params)?;
                let delete_file = optional_bool(params, "delete_file")?.unwrap_or(false);
                manager
                    .remove(&id, delete_file)
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "id": id, "removed": true, "deleted_file": delete_file }))
            }
            "set_limit" => {
                let limit = match params.get("bytes_per_sec") {
                    None => {
                        return Err(
                            "params.bytes_per_sec is required (use null for unlimited)".into()
                        )
                    }
                    Some(Value::Null) => None,
                    Some(v) => Some(
                        v.as_u64()
                            .ok_or("params.bytes_per_sec must be a non-negative integer or null")?,
                    ),
                };
                to_json(&manager.set_limit(limit).map_err(|e| e.to_string())?)
            }
            "set_max_active" => {
                let count = params
                    .get("count")
                    .and_then(Value::as_u64)
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or("params.count must be a positive integer")?;
                to_json(&manager.set_max_active(count).map_err(|e| e.to_string())?)
            }
            "settings" => to_json(&manager.settings()),
            other => Err(format!("unknown method downloads.{other}")),
        }
    }

    /// Stop every transfer, flush state and stop the runtime. Idempotent.
    pub fn shutdown(&self) {
        let (Ok(manager), Some(runtime)) = (&self.manager, &self.runtime) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        // The manager is shared by Arc internally; run its async shutdown on its own runtime and
        // wait from here, which is safe from sync and async hosts alike.
        let manager = manager.clone();
        runtime.spawn(async move {
            manager.shutdown().await;
            let _ = tx.send(());
        });
        let _ = rx.recv_timeout(SHUTDOWN_WAIT);
    }
}

impl Default for DownloadsService {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DownloadsService {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_secs(2));
        }
    }
}

fn parse<T: DeserializeOwned>(params: &Value) -> Result<T, String> {
    let params = if params.is_null() { &json!({}) } else { params };
    serde_json::from_value(params.clone()).map_err(|e| format!("invalid params: {e}"))
}

fn id(params: &Value) -> Result<String, String> {
    params
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "params.id must be a string".to_string())
}

fn optional_bool(params: &Value, key: &str) -> Result<Option<bool>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("params.{key} must be a boolean")),
    }
}

fn to_json<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}
