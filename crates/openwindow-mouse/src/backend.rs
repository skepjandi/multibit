//! The OS side of the mouse module behind a trait, so the service is testable without an
//! event tap. The real implementation lives in `macos.rs`; every other OS reports unsupported.

use crate::model::{Button, ModKey, Settings};
use serde::Serialize;
use std::time::Duration;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BackendStatus {
    /// The event tap is installed and processing events.
    pub running: bool,
    /// The OS permission needed to tap and post input events is granted.
    pub permission: bool,
    /// Why the backend is not running, when it should be.
    pub error: Option<String>,
}

/// A mouse button press seen while capturing (the UI's "press a button" field).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapturedButton {
    pub button: Button,
    pub modifiers: Vec<ModKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunningApp {
    pub bundle_id: String,
    pub name: String,
}

/// All methods take `&self`: the backend synchronizes internally (the service shares it
/// between request threads).
pub trait MouseBackend: Send + Sync {
    /// Make `settings` take effect. Called after every change and once at start; must be
    /// idempotent. Installs the tap when `settings.enabled`, removes it (and restores pointer
    /// settings) when not. An `Err` means the settings are saved but not active.
    fn apply(&self, settings: &Settings) -> Result<(), String>;

    fn status(&self) -> BackendStatus;

    /// Wait for the next mouse button press, swallow it (it must not click anything) and report
    /// it. `Err` on timeout, missing permission or another capture in progress.
    fn capture_button(&self, timeout: Duration) -> Result<CapturedButton, String>;

    /// Regular GUI applications currently running, sorted by name.
    fn running_apps(&self) -> Result<Vec<RunningApp>, String>;

    /// Remove the tap and restore system pointer settings. Called on daemon shutdown.
    fn stop(&self);
}

/// Backend for OSes without an implementation: every call fails with a clear reason.
pub struct Unsupported;

const REASON: &str = "mouse customization is only implemented for macOS";

impl MouseBackend for Unsupported {
    fn apply(&self, settings: &Settings) -> Result<(), String> {
        if settings.enabled {
            Err(REASON.into())
        } else {
            Ok(())
        }
    }
    fn status(&self) -> BackendStatus {
        BackendStatus {
            running: false,
            permission: false,
            error: Some(REASON.into()),
        }
    }
    fn capture_button(&self, _: Duration) -> Result<CapturedButton, String> {
        Err(REASON.into())
    }
    fn running_apps(&self) -> Result<Vec<RunningApp>, String> {
        Err(REASON.into())
    }
    fn stop(&self) {}
}

/// Builds the backend for the service; tests pass a fake.
pub type BackendFactory = Box<dyn Fn() -> Box<dyn MouseBackend> + Send>;

/// The backend of the OS this binary runs on.
pub fn system() -> Box<dyn MouseBackend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(crate::macos::MacBackend::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(Unsupported)
    }
}
