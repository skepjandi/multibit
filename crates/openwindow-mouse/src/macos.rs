//! The macOS mouse backend: a `CGEventTap` that smooths and remaps what the mouse sends.
//!
//! * Needs the Accessibility permission. Without it [`MouseBackend::apply`] returns an error,
//!   but a background thread keeps retrying every 5 s so granting the permission later works.
//! * Notched wheel scrolling is replaced by pixel scroll events (optionally with trackpad
//!   gesture phases and momentum); continuous/trackpad scrolling is never touched.
//! * Button remaps run through the pure engines in [`crate::buttons`]; the backend only
//!   translates events and performs the resulting actions.
//! * Drag gestures: `ScrollAndNavigate` posts phased pixel scroll events (what a two-finger
//!   swipe produces), so swipe-to-navigate works in apps that honor scroll phases. The Spaces
//!   and Desktop/Launchpad gestures fire the matching system action once the drag passes a
//!   distance threshold; they do not synthesize the private dock-swipe trackpad events, so
//!   there is no live animation that follows the drag.
//! * Pointer settings change the system acceleration curve through IOHID (see `pointer`).
//!
//! Private/undocumented API: none. The IOHID acceleration key and the `NSSystemDefined`
//! subtype-8 media key events are long-standing but not formally documented.
//!
//! Verified only by unit tests of the pure helpers; the tap, event posting and the IOKit calls
//! need Accessibility and real hardware.

mod actions;
mod apps;
mod core;
mod gestures;
mod keys;
mod pointer;
mod post;
mod system;
mod tap;

use crate::backend::{BackendStatus, CapturedButton, MouseBackend, RunningApp};
use crate::model::Settings;
use accessibility_sys::AXIsProcessTrusted;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tap::{Session, Shared, PERMISSION_MESSAGE};

struct Inner {
    settings: Settings,
    session: Option<Session>,
    tuner: pointer::PointerTuner,
    pointer_error: Option<String>,
    /// Button captures in progress; the tap stays up for them even while disabled.
    captures: usize,
}

pub struct MacBackend {
    shared: Arc<Shared>,
    inner: Mutex<Inner>,
}

impl MacBackend {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Shared::new()),
            inner: Mutex::new(Inner {
                settings: Settings::default(),
                session: None,
                tuner: pointer::PointerTuner::default(),
                pointer_error: None,
                captures: 0,
            }),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts or stops the tap session so it matches what is wanted right now.
    fn reconcile(&self, inner: &mut Inner) -> Result<(), String> {
        let wanted = inner.settings.enabled || inner.captures > 0;
        match (&inner.session, wanted) {
            (None, true) => {
                let (session, first) = Session::start(&self.shared);
                inner.session = Some(session);
                first
            }
            (Some(_), true) => {
                if self.shared.running.load(Ordering::SeqCst) {
                    Ok(())
                } else {
                    Err(self
                        .shared
                        .current_error()
                        .unwrap_or_else(|| PERMISSION_MESSAGE.to_owned()))
                }
            }
            (Some(_), false) => {
                inner.session = None;
                Ok(())
            }
            (None, false) => Ok(()),
        }
    }

    fn release(&self, inner: &mut Inner) {
        inner.session = None;
        inner.tuner.restore();
        inner.pointer_error = None;
    }
}

impl Default for MacBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MacBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

impl MouseBackend for MacBackend {
    fn apply(&self, settings: &Settings) -> Result<(), String> {
        let mut inner = self.inner();
        inner.settings = settings.clone();
        self.shared
            .track_apps
            .store(!settings.apps.is_empty(), Ordering::Relaxed);
        self.shared.core().apply_settings(settings.clone());
        if settings.enabled {
            inner.pointer_error = inner.tuner.apply(&settings.pointer).err();
        } else {
            inner.tuner.restore();
            inner.pointer_error = None;
        }
        self.reconcile(&mut inner)
    }

    fn status(&self) -> BackendStatus {
        let inner = self.inner();
        let running = self.shared.running.load(Ordering::SeqCst);
        // SAFETY: plain query without arguments.
        let permission = unsafe { AXIsProcessTrusted() };
        let tap_error = if inner.settings.enabled && !running {
            Some(
                self.shared
                    .current_error()
                    .unwrap_or_else(|| PERMISSION_MESSAGE.to_owned()),
            )
        } else {
            None
        };
        let error = tap_error.or_else(|| {
            inner
                .pointer_error
                .as_ref()
                .map(|e| format!("pointer settings: {e}"))
        });
        BackendStatus {
            running,
            permission,
            error,
        }
    }

    fn capture_button(&self, timeout: Duration) -> Result<CapturedButton, String> {
        {
            let mut inner = self.inner();
            inner.captures += 1;
            if let Err(err) = self.reconcile(&mut inner) {
                inner.captures -= 1;
                let _ = self.reconcile(&mut inner);
                return Err(err);
            }
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let begun = self.shared.core().begin_capture(tx);
        let result = begun.and_then(|()| {
            let received = rx
                .recv_timeout(timeout)
                .map_err(|_| "timed out waiting for a mouse button press".to_owned());
            self.shared.core().end_capture();
            received
        });
        let mut inner = self.inner();
        inner.captures -= 1;
        let _ = self.reconcile(&mut inner);
        result
    }

    fn running_apps(&self) -> Result<Vec<RunningApp>, String> {
        Ok(apps::running_apps())
    }

    fn stop(&self) {
        let mut inner = self.inner();
        inner.settings.enabled = false;
        self.release(&mut inner);
    }
}
