//! `update.*`: find a newer MultiBit release on GitHub and install it.
//!
//! The daemon checks `releases/latest` of this repository (once a day unless switched off, or
//! on request), and on request downloads the installer for this machine, verifies its SHA-256
//! against what GitHub published, stages it, and swaps it in after the app has quit. Nothing
//! is ever installed without an explicit `update.install` followed by `update.apply`.
//! Install is implemented for the macOS app bundle; elsewhere only the check works.

mod fetch;
mod release;

#[cfg(target_os = "macos")]
#[path = "install_macos.rs"]
mod install;
#[cfg(not(target_os = "macos"))]
#[path = "install_other.rs"]
mod install;

pub use release::Version;

use release::{Installer, Latest};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// The first background check waits, so launching the app is never slowed by the network.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("{0}")]
    Network(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Io(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Busy(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Idle,
    Checking,
    Downloading,
    Staging,
    /// Staged and verified; `update.apply` swaps it in.
    Ready,
    Failed,
}

#[derive(Debug, Serialize, Deserialize)]
struct Settings {
    auto_check: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { auto_check: true }
    }
}

struct State {
    phase: Phase,
    latest: Option<Latest>,
    checked_at: Option<u64>,
    /// Bytes downloaded of the installer.
    downloaded: u64,
    error: Option<String>,
    staged: Option<PathBuf>,
}

struct Shared {
    state: Mutex<State>,
    settings: Mutex<Settings>,
    settings_path: PathBuf,
    work_dir: PathBuf,
    stop: Mutex<bool>,
    wake: Condvar,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere must not take the whole daemon's update state down with it.
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn current() -> Version {
    // Cargo guarantees a numeric `major.minor.patch` package version.
    Version::parse(CURRENT_VERSION).unwrap_or_else(|| unreachable!("package version is semver"))
}

fn latest_release_url() -> Result<String, UpdateError> {
    let path = REPOSITORY
        .strip_prefix("https://github.com/")
        .ok_or_else(|| UpdateError::Invalid("the repository is not on GitHub".into()))?;
    Ok(format!(
        "https://api.github.com/repos/{}/releases/latest",
        path.trim_end_matches('/')
    ))
}

impl Shared {
    fn status(&self) -> Value {
        let state = lock(&self.state);
        let target = install::target();
        let installable = state.latest.as_ref().is_some_and(|l| l.installer.is_some());
        let blocker = match (&target, installable) {
            (Err(e), _) => Some(e.to_string()),
            (Ok(_), false) if state.latest.is_some() => {
                Some("this release has no installer for this machine".to_owned())
            }
            _ => None,
        };
        let size = state
            .latest
            .as_ref()
            .and_then(|l| l.installer.as_ref())
            .map_or(0, |i| i.size);
        let latest = state.latest.as_ref();
        json!({
            "current": CURRENT_VERSION,
            "latest": latest.map(|l| l.version.to_string()),
            "available": latest.is_some_and(|l| l.version > current()),
            "release_url": latest.map(|l| l.release_url.clone()),
            "notes": latest.map(|l| l.notes.clone()),
            "published_at": latest.and_then(|l| l.published_at.clone()),
            "checked_at": state.checked_at,
            "phase": state.phase,
            "progress": if size == 0 { 0.0 } else { (state.downloaded as f64 / size as f64).min(1.0) },
            "installer_size": size,
            "error": state.error,
            "auto_check": lock(&self.settings).auto_check,
            "can_install": blocker.is_none() && latest.is_some_and(|l| l.version > current()),
            "install_blocker": blocker,
        })
    }

    /// Asks GitHub for the newest release. A no-op while an install is under way or staged.
    fn check(&self) -> Result<(), UpdateError> {
        {
            let mut state = lock(&self.state);
            match state.phase {
                Phase::Checking | Phase::Downloading | Phase::Staging | Phase::Ready => {
                    return Ok(())
                }
                Phase::Idle | Phase::Failed => {
                    state.phase = Phase::Checking;
                    state.error = None;
                }
            }
        }
        let outcome = fetch::get_json(&latest_release_url()?).and_then(|release| {
            release::latest_from(release, std::env::consts::OS, std::env::consts::ARCH)
        });
        let mut state = lock(&self.state);
        state.phase = Phase::Idle;
        match outcome {
            Ok(latest) => {
                state.latest = Some(latest);
                state.checked_at = Some(now());
                Ok(())
            }
            Err(error) => {
                state.error = Some(error.to_string());
                Err(error)
            }
        }
    }

    fn start_install(self: &Arc<Self>) -> Result<(), UpdateError> {
        let (latest, installer) = {
            let mut state = lock(&self.state);
            match state.phase {
                Phase::Idle | Phase::Failed => {}
                Phase::Ready => return Ok(()),
                _ => return Err(UpdateError::Busy("an update is already in progress".into())),
            }
            let latest = state
                .latest
                .clone()
                .filter(|l| l.version > current())
                .ok_or_else(|| {
                    UpdateError::Invalid("no newer version is known; check first".into())
                })?;
            let installer = latest.installer.clone().ok_or_else(|| {
                UpdateError::Unsupported("this release has no installer for this machine".into())
            })?;
            install::target()?;
            state.phase = Phase::Downloading;
            state.downloaded = 0;
            state.error = None;
            (latest, installer)
        };
        let shared = Arc::clone(self);
        std::thread::Builder::new()
            .name("multibit-update-install".into())
            .spawn(move || {
                let result = shared.download_and_stage(&latest, &installer);
                let mut state = lock(&shared.state);
                match result {
                    Ok(staged) => {
                        state.phase = Phase::Ready;
                        state.staged = Some(staged);
                    }
                    Err(error) => {
                        state.phase = Phase::Failed;
                        state.error = Some(error.to_string());
                    }
                }
            })
            .map(drop)
            .map_err(|e| {
                let mut state = lock(&self.state);
                state.phase = Phase::Failed;
                UpdateError::Io(format!("cannot start the download: {e}"))
            })
    }

    fn download_and_stage(
        &self,
        latest: &Latest,
        installer: &Installer,
    ) -> Result<PathBuf, UpdateError> {
        let sha256 =
            match (&installer.sha256, &installer.checksum_url) {
                (Some(hex), _) => hex.clone(),
                (None, Some(url)) => release::checksum_for(&fetch::get_text(url)?, &installer.name)
                    .ok_or_else(|| {
                        UpdateError::Invalid(
                            "the release's checksum file does not list the installer".into(),
                        )
                    })?,
                (None, None) => return Err(UpdateError::Invalid(
                    "the release publishes no SHA-256 for the installer; refusing to install it"
                        .into(),
                )),
            };
        let target = install::target()?;
        std::fs::create_dir_all(&self.work_dir).map_err(|e| UpdateError::Io(e.to_string()))?;
        restrict(&self.work_dir)?;
        let dmg = self.work_dir.join(&installer.name);
        fetch::download(&installer.url, &dmg, installer.size, &sha256, &|done| {
            lock(&self.state).downloaded = done;
        })?;
        lock(&self.state).phase = Phase::Staging;
        let staged = install::stage(&dmg, &target, &latest.version.to_string(), &self.work_dir);
        let _ = std::fs::remove_file(&dmg);
        staged
    }

    fn apply(&self, ui_pid: u32) -> Result<(), UpdateError> {
        let staged = {
            let state = lock(&self.state);
            match (state.phase, &state.staged) {
                (Phase::Ready, Some(staged)) => staged.clone(),
                _ => {
                    return Err(UpdateError::Invalid(
                        "no update is ready; run update.install first".into(),
                    ))
                }
            }
        };
        install::apply(&install::target()?, &staged, &self.work_dir, ui_pid)
    }

    fn set_auto_check(&self, enabled: bool) -> Result<(), UpdateError> {
        let mut settings = lock(&self.settings);
        settings.auto_check = enabled;
        if let Some(dir) = self.settings_path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| UpdateError::Io(e.to_string()))?;
        }
        let bytes =
            serde_json::to_vec_pretty(&*settings).map_err(|e| UpdateError::Io(e.to_string()))?;
        std::fs::write(&self.settings_path, bytes).map_err(|e| UpdateError::Io(e.to_string()))
    }

    /// Sleeps up to `duration`; false when the service is shutting down.
    fn sleep(&self, duration: Duration) -> bool {
        let stop = lock(&self.stop);
        let (stop, _) = self
            .wake
            .wait_timeout_while(stop, duration, |stopped| !*stopped)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        !*stop
    }

    fn background_checks(&self) {
        let mut wait = FIRST_CHECK_DELAY;
        while self.sleep(wait) {
            if lock(&self.settings).auto_check {
                // A failed background check is visible in `update.status`; nothing else to do.
                let _ = self.check();
            }
            wait = CHECK_EVERY;
        }
    }
}

/// Owner-only: the downloaded installer must not be swappable by another local user between
/// verification and mounting.
fn restrict(dir: &std::path::Path) -> Result<(), UpdateError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| UpdateError::Io(e.to_string()))?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

pub struct UpdateService {
    shared: Arc<Shared>,
    checker: Mutex<Option<JoinHandle<()>>>,
}

impl UpdateService {
    /// Reads the saved settings and starts the daily background check.
    pub fn new() -> Self {
        let service = Self::at(multibit_config::data_dir());
        let shared = Arc::clone(&service.shared);
        let spawned = std::thread::Builder::new()
            .name("multibit-update-check".into())
            .spawn(move || shared.background_checks());
        // Without the thread the daemon still serves manual checks.
        *lock(&service.checker) = spawned.ok();
        service
    }

    /// A service keeping its files under `data_dir`, without the background check.
    pub fn at(data_dir: PathBuf) -> Self {
        let settings_path = data_dir.join("update.json");
        let settings = std::fs::read(&settings_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    phase: Phase::Idle,
                    latest: None,
                    checked_at: None,
                    downloaded: 0,
                    error: None,
                    staged: None,
                }),
                settings: Mutex::new(settings),
                settings_path,
                work_dir: data_dir.join("update"),
                stop: Mutex::new(false),
                wake: Condvar::new(),
            }),
            checker: Mutex::new(None),
        }
    }

    /// `None` when `method` is not an `update.*` method.
    pub fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        let shared = &self.shared;
        let result = match method {
            "update.status" => Ok(()),
            "update.check" => shared.check(),
            "update.install" => shared.start_install(),
            "update.apply" => {
                let ui_pid = params
                    .get("ui_pid")
                    .and_then(Value::as_u64)
                    .and_then(|pid| u32::try_from(pid).ok())
                    .unwrap_or(0);
                shared.apply(ui_pid)
            }
            "update.set_auto_check" => match params.get("enabled").and_then(Value::as_bool) {
                Some(enabled) => shared.set_auto_check(enabled),
                None => Err(UpdateError::Invalid(
                    "missing boolean parameter: enabled".into(),
                )),
            },
            _ => return None,
        };
        Some(result.map(|()| shared.status()).map_err(|e| e.to_string()))
    }

    /// Stops the background check.
    pub fn shutdown(&self) {
        *lock(&self.shared.stop) = true;
        self.shared.wake.notify_all();
        if let Some(handle) = lock(&self.checker).take() {
            let _ = handle.join();
        }
    }
}

impl Default for UpdateService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service() -> (tempfile::TempDir, UpdateService) {
        let dir = tempfile::tempdir().unwrap();
        let service = UpdateService::at(dir.path().to_path_buf());
        (dir, service)
    }

    fn call(service: &UpdateService, method: &str, params: Value) -> Result<Value, String> {
        service.handle(method, &params).expect("update method")
    }

    #[test]
    fn only_the_update_namespace_is_handled() {
        let (_dir, service) = service();
        assert!(service.handle("windows.list", &Value::Null).is_none());
        assert!(service.handle("update.nope", &Value::Null).is_none());
    }

    #[test]
    fn status_before_any_check_reports_the_running_version() {
        let (_dir, service) = service();
        let status = call(&service, "update.status", Value::Null).unwrap();
        assert_eq!(status["current"], CURRENT_VERSION);
        assert_eq!(status["latest"], Value::Null);
        assert_eq!(status["available"], false);
        assert_eq!(status["phase"], "idle");
        assert_eq!(status["auto_check"], true);
    }

    #[test]
    fn install_and_apply_need_a_known_newer_version() {
        let (_dir, service) = service();
        let error = call(&service, "update.install", Value::Null).unwrap_err();
        assert!(error.contains("check first"), "{error}");
        let error = call(&service, "update.apply", Value::Null).unwrap_err();
        assert!(error.contains("update.install"), "{error}");
    }

    #[test]
    fn auto_check_choice_survives_a_restart() {
        let (dir, service) = service();
        let status = call(
            &service,
            "update.set_auto_check",
            json!({ "enabled": false }),
        )
        .unwrap();
        assert_eq!(status["auto_check"], false);
        let reopened = UpdateService::at(dir.path().to_path_buf());
        let status = call(&reopened, "update.status", Value::Null).unwrap();
        assert_eq!(status["auto_check"], false);
        assert!(call(&reopened, "update.set_auto_check", json!({})).is_err());
    }

    #[test]
    fn a_newer_release_is_reported_and_an_older_one_is_not() {
        let (_dir, service) = service();
        for (version, available) in [("99.0.0", true), (CURRENT_VERSION, false)] {
            lock(&service.shared.state).latest = Some(Latest {
                version: Version::parse(version).unwrap(),
                release_url: "https://github.com/x/y/releases/tag/v".into(),
                notes: String::new(),
                published_at: None,
                installer: None,
            });
            let status = call(&service, "update.status", Value::Null).unwrap();
            assert_eq!(status["available"], available, "{version}");
        }
    }

    #[test]
    fn shutdown_stops_the_waiting_background_thread_promptly() {
        let (_dir, service) = service();
        let shared = Arc::clone(&service.shared);
        let handle = std::thread::spawn(move || shared.background_checks());
        *lock(&service.checker) = Some(handle);
        let started = std::time::Instant::now();
        service.shutdown();
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
