//! OS permissions MultiBit needs, with their state and a way to ask for each.
//!
//! Only macOS gates anything behind a per-app permission today; every other OS reports an
//! empty list. The catalogue (what each permission unlocks) is plain data so the daemon, CLI and
//! UI all describe the permissions the same way.
//!
//! Permissions belong to the process that runs `multibitd`: the MultiBit app when it started the
//! daemon, otherwise the terminal that did. Granting to the wrong one has no effect.

use serde::Serialize;

#[cfg(target_os = "macos")]
mod macos;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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
    /// Whether granting needs the app to be restarted before the OS honours it.
    pub needs_restart: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PermissionStatus {
    #[serde(flatten)]
    pub permission: Permission,
    pub state: PermissionState,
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

/// Current state of every permission in [`catalog`]. Never prompts.
pub fn statuses() -> Vec<PermissionStatus> {
    catalog()
        .iter()
        .map(|p| PermissionStatus {
            permission: p.clone(),
            state: state(p.id),
        })
        .collect()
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
