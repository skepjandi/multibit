//! OS permissions MultiBit needs, with their state and a way to ask for each.
//!
//! Only macOS gates anything behind a per-app permission today; every other OS reports an
//! empty list. The catalogue (what each permission unlocks) is plain data so the daemon, CLI and
//! UI all describe the permissions the same way.
//!
//! Permissions belong to the process that runs `multibitd`: the MultiBit app when it started the
//! daemon, otherwise the terminal that did. Granting to the wrong one has no effect.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "macos")]
mod macos;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionState {
    Granted,
    /// The user refused, or the OS cannot tell "refused" from "never asked".
    Denied,
    /// The OS has not asked yet; requesting shows the system prompt.
    NotDetermined,
    /// Cannot be checked without side effects (e.g. the target app is not running).
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Permission {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// The features that stop working without it.
    pub required_for: &'static [&'static str],
    /// Optional permissions only matter for one rarely used feature; setup does not insist.
    pub optional: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PermissionStatus {
    #[serde(flatten)]
    pub permission: Permission,
    /// What the OS says right now, read by a fresh process (a long-running process can keep
    /// seeing an old answer after the user flips the switch).
    pub state: PermissionState,
    /// False when `state` is granted but this daemon process still sees it as missing: the
    /// grant takes effect after a restart.
    pub active: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum PermissionError {
    #[error("unknown permission: {0}")]
    Unknown(String),
    #[error("{0}")]
    Failed(String),
}

/// Every permission this OS asks for, in the order setup walks through them.
pub fn catalog() -> &'static [Permission] {
    #[cfg(target_os = "macos")]
    {
        macos::CATALOG
    }
    #[cfg(not(target_os = "macos"))]
    {
        &[]
    }
}

/// Set whenever [`statuses`] finds a permission the user granted that this process cannot see
/// yet; the daemon restarts itself on it.
static RESTART_WANTED: AtomicBool = AtomicBool::new(false);

/// Current state of every permission in [`catalog`]. Never prompts.
pub fn statuses() -> Vec<PermissionStatus> {
    let fresh = probe_states();
    let items: Vec<PermissionStatus> = catalog()
        .iter()
        .map(|p| {
            let live = state(p.id);
            let (state, active) = combine(fresh.as_ref().and_then(|f| f.get(p.id)).copied(), live);
            PermissionStatus {
                permission: p.clone(),
                state,
                active,
            }
        })
        .collect();
    RESTART_WANTED.store(
        items.iter().any(|i| !i.permission.optional && !i.active),
        Ordering::Relaxed,
    );
    items
}

/// Whether the last [`statuses`] call found a required permission that only a restart applies.
pub fn restart_wanted() -> bool {
    RESTART_WANTED.load(Ordering::Relaxed)
}

/// Whether every required permission is already visible to this process (cheap, no probe).
pub fn required_granted_here() -> bool {
    catalog()
        .iter()
        .all(|p| p.optional || state(p.id) == PermissionState::Granted)
}

/// `fresh` is the answer of a freshly started process (when it could be read), `live` this
/// process's own. A grant only the fresh process sees is allowed but not yet active here.
fn combine(fresh: Option<PermissionState>, live: PermissionState) -> (PermissionState, bool) {
    match fresh {
        Some(PermissionState::Granted) if live != PermissionState::Granted => {
            (PermissionState::Granted, false)
        }
        Some(fresh) => (fresh, true),
        None => (live, true),
    }
}

/// Every state as this process sees it, as JSON: the output of `multibitd --permission-probe`.
pub fn probe_json() -> String {
    let map: std::collections::BTreeMap<&str, PermissionState> =
        catalog().iter().map(|p| (p.id, state(p.id))).collect();
    serde_json::to_string(&map).unwrap_or_else(|_| "{}".into())
}

/// Ask a freshly started copy of this executable for the states. `None` when it cannot run.
fn probe_states() -> Option<std::collections::BTreeMap<String, PermissionState>> {
    #[cfg(target_os = "macos")]
    {
        macos::probe()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Current state of one permission. Never prompts. Unknown ids report [`PermissionState::Unknown`].
pub fn state(id: &str) -> PermissionState {
    #[cfg(target_os = "macos")]
    {
        macos::state(id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = id;
        PermissionState::Unknown
    }
}

/// Ask the OS for a permission: shows the system prompt when it has not been asked, otherwise
/// does nothing (the OS never prompts twice; use [`open_settings`] then). Returns the state
/// right after asking; the user may still be looking at the prompt.
pub fn request(id: &str) -> Result<PermissionState, PermissionError> {
    require_known(id)?;
    #[cfg(target_os = "macos")]
    {
        macos::request(id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(PermissionState::Unknown)
    }
}

/// Open the OS settings page where the user can flip the permission by hand.
pub fn open_settings(id: &str) -> Result<(), PermissionError> {
    require_known(id)?;
    #[cfg(target_os = "macos")]
    {
        macos::open_settings(id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(())
    }
}

fn require_known(id: &str) -> Result<(), PermissionError> {
    if catalog().iter().any(|p| p.id == id) {
        Ok(())
    } else {
        Err(PermissionError::Unknown(id.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_ids_are_rejected_before_touching_the_os() {
        assert!(matches!(
            request("nope"),
            Err(PermissionError::Unknown(id)) if id == "nope"
        ));
        assert!(matches!(
            open_settings("nope"),
            Err(PermissionError::Unknown(_))
        ));
    }

    #[test]
    fn a_grant_only_a_fresh_process_sees_is_allowed_but_not_active() {
        use PermissionState::*;
        assert_eq!(combine(Some(Granted), Denied), (Granted, false));
        assert_eq!(combine(Some(Granted), NotDetermined), (Granted, false));
        assert_eq!(combine(Some(Granted), Granted), (Granted, true));
        // A revoked permission is taken at the OS's word at once.
        assert_eq!(combine(Some(Denied), Granted), (Denied, true));
        // No probe answer: fall back to what this process sees.
        assert_eq!(combine(None, Denied), (Denied, true));
    }

    #[test]
    fn probe_output_round_trips() {
        let parsed: std::collections::BTreeMap<String, PermissionState> =
            serde_json::from_str(&probe_json()).unwrap();
        assert_eq!(parsed.len(), catalog().len());
    }

    #[test]
    fn catalog_ids_are_unique_and_documented() {
        let mut seen = std::collections::HashSet::new();
        for p in catalog() {
            assert!(seen.insert(p.id), "duplicate {}", p.id);
            assert!(!p.name.is_empty() && !p.description.is_empty());
            assert!(!p.required_for.is_empty(), "{} unlocks nothing", p.id);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_asks_for_the_permissions_the_modules_check() {
        let ids: Vec<_> = catalog().iter().map(|p| p.id).collect();
        for needed in ["accessibility", "input_monitoring", "screen_recording"] {
            assert!(ids.contains(&needed), "{needed} missing");
        }
    }
}
