//! `permissions.*` and `setup.*` methods: the first-run onboarding.
//!
//! `permissions.*` is a thin view over `multibit_platform::permissions`. `setup.*` remembers
//! whether the user has been through onboarding, in `setup.json` beside the other program state.
//! The file stores the onboarding revision that was completed, so bumping [`REVISION`] shows
//! onboarding once more to people who finished an older one.

use super::Module;
use multibit_platform::permissions::{self, PermissionState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

/// Bump when onboarding gains a step existing users should see.
const REVISION: u32 = 1;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    completed_revision: u32,
}

pub struct Setup {
    path: PathBuf,
    saved: Mutex<Saved>,
}

impl Setup {
    pub fn new() -> Self {
        Self::at(multibit_config::data_dir().join("setup.json"))
    }

    pub fn at(path: PathBuf) -> Self {
        let saved = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            saved: Mutex::new(saved),
        }
    }

    fn status(&self) -> Result<Value, String> {
        let saved = self.saved.lock().map_err(|e| e.to_string())?;
        Ok(json!({
            "completed": saved.completed_revision >= REVISION,
            "revision": REVISION,
        }))
    }

    fn mark(&self, completed_revision: u32) -> Result<Value, String> {
        let mut saved = self.saved.lock().map_err(|e| e.to_string())?;
        let next = Saved { completed_revision };
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot save setup state: {e}"))?;
        }
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, bytes).map_err(|e| format!("cannot save setup state: {e}"))?;
        *saved = next;
        drop(saved);
        self.status()
    }
}

impl Default for Setup {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Setup {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        Some(match method {
            "setup.status" => self.status(),
            "setup.complete" => self.mark(REVISION),
            "setup.reset" => self.mark(0),
            "permissions.status" => Ok(permissions_status()),
            "permissions.request" => permission_id(params).and_then(|id| {
                permissions::request(&id)
                    .map(|state| json!({ "id": id, "state": state }))
                    .map_err(|e| e.to_string())
            }),
            "permissions.open_settings" => permission_id(params).and_then(|id| {
                permissions::open_settings(&id)
                    .map(|()| Value::Null)
                    .map_err(|e| e.to_string())
            }),
            _ => return None,
        })
    }
}

fn permission_id(params: &Value) -> Result<String, String> {
    params
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "missing parameter: id".to_string())
}

fn permissions_status() -> Value {
    let items = permissions::statuses();
    let missing_required = items
        .iter()
        .filter(|p| !p.permission.optional && p.state != PermissionState::Granted)
        .count();
    json!({
        "os": std::env::consts::OS,
        "permissions": items,
        "missing_required": missing_required,
        // A required permission was granted that only a restart makes this daemon see; the
        // daemon restarts itself, the app shows "applying" until it is back.
        "restart_required": permissions::restart_wanted(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(dir: &tempfile::TempDir) -> Setup {
        Setup::at(dir.path().join("state").join("setup.json"))
    }

    fn call(s: &Setup, method: &str, params: Value) -> Result<Value, String> {
        s.handle(method, &params)
            .expect("method is in the namespace")
    }

    #[test]
    fn fresh_install_has_not_completed_setup() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            call(&setup(&dir), "setup.status", Value::Null).unwrap()["completed"],
            false
        );
    }

    #[test]
    fn completion_survives_a_restart_and_reset_undoes_it() {
        let dir = tempfile::tempdir().unwrap();
        call(&setup(&dir), "setup.complete", Value::Null).unwrap();
        let reopened = setup(&dir);
        assert_eq!(
            call(&reopened, "setup.status", Value::Null).unwrap()["completed"],
            true
        );
        call(&reopened, "setup.reset", Value::Null).unwrap();
        assert_eq!(
            call(&setup(&dir), "setup.status", Value::Null).unwrap()["completed"],
            false
        );
    }

    #[test]
    fn an_older_revision_is_shown_onboarding_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("setup.json");
        std::fs::write(&path, br#"{"completed_revision": 0}"#).unwrap();
        assert_eq!(
            call(&Setup::at(path), "setup.status", Value::Null).unwrap()["completed"],
            false
        );
    }

    #[test]
    fn a_corrupt_state_file_means_not_completed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("setup.json");
        std::fs::write(&path, b"{nope").unwrap();
        assert_eq!(
            call(&Setup::at(path), "setup.status", Value::Null).unwrap()["completed"],
            false
        );
    }

    #[test]
    fn permission_calls_need_a_known_id() {
        let dir = tempfile::tempdir().unwrap();
        let s = setup(&dir);
        assert!(call(&s, "permissions.request", json!({}))
            .unwrap_err()
            .contains("missing parameter"));
        assert!(
            call(&s, "permissions.open_settings", json!({ "id": "nope" }))
                .unwrap_err()
                .contains("unknown permission")
        );
    }

    #[test]
    fn status_lists_what_the_os_asks_for() {
        let dir = tempfile::tempdir().unwrap();
        let status = call(&setup(&dir), "permissions.status", Value::Null).unwrap();
        let listed = status["permissions"].as_array().unwrap().len();
        assert_eq!(listed, permissions::catalog().len());
    }

    #[test]
    fn other_namespaces_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        assert!(setup(&dir).handle("mouse.status", &Value::Null).is_none());
    }
}
