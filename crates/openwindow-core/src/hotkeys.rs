//! Global hotkey bookkeeping: which configured chords are registered with the OS and why the
//! others are not. The OS side lives behind [`HotkeyBackend`].

use openwindow_config::HotkeyEntry;
use openwindow_platform::{
    Chord, HotkeyBackend, HotkeyBinding, HotkeyCallback, HotkeyGuard, PlatformError,
};
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HotkeyRow {
    pub chord: String,
    pub method: String,
    pub params: Value,
    pub registered: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HotkeyStatus {
    /// Hotkeys are live: the OS accepted the registration.
    pub enabled: bool,
    /// False only when the OS refused for lack of a permission.
    pub permission_ok: bool,
    pub error: Option<String>,
}

pub struct Hotkeys {
    backend: Option<Box<dyn HotkeyBackend>>,
    entries: Vec<HotkeyEntry>,
    rows: Vec<HotkeyRow>,
    status: HotkeyStatus,
    // Held only to keep the registration alive; dropping it unregisters.
    guard: Option<HotkeyGuard>,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self::new()
    }
}

impl Hotkeys {
    /// No backend yet: every chord is listed as unregistered.
    pub fn new() -> Self {
        Self {
            backend: None,
            entries: Vec::new(),
            rows: Vec::new(),
            status: HotkeyStatus {
                enabled: false,
                permission_ok: true,
                error: Some("global hotkeys have not been started".into()),
            },
            guard: None,
        }
    }

    pub fn set_backend(&mut self, backend: Box<dyn HotkeyBackend>) {
        self.backend = Some(backend);
    }

    pub fn rows(&self) -> &[HotkeyRow] {
        &self.rows
    }

    pub fn status(&self) -> &HotkeyStatus {
        &self.status
    }

    /// The method and params bound to registration id `id`.
    pub fn action(&self, id: u32) -> Option<(&str, &Value)> {
        self.entries
            .get(id as usize)
            .map(|e| (e.action.method.as_str(), &e.action.params))
    }

    /// Registration failed only because the OS wants a permission; worth retrying later.
    pub fn wants_retry(&self) -> bool {
        self.backend.is_some() && !self.status.enabled && !self.status.permission_ok
    }

    /// Replace the registered set with `entries`. Chords the platform cannot parse are listed
    /// with their error; the rest are registered together. `callback` receives the index into
    /// `entries`.
    pub fn register(&mut self, entries: &[HotkeyEntry], callback: HotkeyCallback) {
        self.guard = None;
        self.entries = entries.to_vec();
        let mut bindings = Vec::new();
        self.rows = entries
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let parsed = Chord::parse(&entry.chord);
                let error = match &parsed {
                    Ok(chord) => {
                        bindings.push(HotkeyBinding {
                            id: i as u32,
                            chord: chord.clone(),
                        });
                        None
                    }
                    Err(e) => Some(e.to_string()),
                };
                HotkeyRow {
                    chord: entry.chord.clone(),
                    method: entry.action.method.clone(),
                    params: entry.action.params.clone(),
                    registered: false,
                    error,
                }
            })
            .collect();
        let Some(backend) = &self.backend else {
            self.status = HotkeyStatus {
                enabled: false,
                permission_ok: true,
                error: Some("no global hotkey backend on this platform".into()),
            };
            return;
        };
        if bindings.is_empty() {
            self.status = HotkeyStatus {
                enabled: true,
                permission_ok: true,
                error: None,
            };
            return;
        }
        match backend.register(bindings, callback) {
            Ok(guard) => {
                self.guard = Some(guard);
                for row in self.rows.iter_mut().filter(|r| r.error.is_none()) {
                    row.registered = true;
                }
                self.status = HotkeyStatus {
                    enabled: true,
                    permission_ok: true,
                    error: None,
                };
            }
            Err(e) => {
                let message = e.to_string();
                for row in self.rows.iter_mut().filter(|r| r.error.is_none()) {
                    row.error = Some(message.clone());
                }
                self.status = HotkeyStatus {
                    enabled: false,
                    permission_ok: !matches!(e, PlatformError::PermissionDenied(_)),
                    error: Some(message),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openwindow_config::HotkeyAction;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    type Captured = Arc<Mutex<Option<(Vec<HotkeyBinding>, HotkeyCallback)>>>;

    struct Fake {
        captured: Captured,
        result: fn() -> Result<(), PlatformError>,
    }

    impl HotkeyBackend for Fake {
        fn register(
            &self,
            bindings: Vec<HotkeyBinding>,
            on_trigger: HotkeyCallback,
        ) -> Result<HotkeyGuard, PlatformError> {
            (self.result)()?;
            *self.captured.lock().unwrap() = Some((bindings, on_trigger));
            let captured = Arc::clone(&self.captured);
            Ok(HotkeyGuard::new(DropClear(captured)))
        }
    }

    /// Unregisters (clears the capture) when the guard drops.
    struct DropClear(Captured);
    impl Drop for DropClear {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = None;
        }
    }

    fn entry(chord: &str, method: &str) -> HotkeyEntry {
        HotkeyEntry {
            chord: chord.into(),
            action: HotkeyAction {
                method: method.into(),
                params: json!({}),
            },
        }
    }

    fn hotkeys(result: fn() -> Result<(), PlatformError>) -> (Hotkeys, Captured) {
        let captured: Captured = Arc::default();
        let mut h = Hotkeys::new();
        h.set_backend(Box::new(Fake {
            captured: Arc::clone(&captured),
            result,
        }));
        (h, captured)
    }

    #[test]
    fn registers_parseable_chords_and_reports_the_rest() {
        let (mut h, captured) = hotkeys(|| Ok(()));
        h.register(
            &[entry("alt+h", "a"), entry("alt+bogus", "b")],
            Box::new(|_| {}),
        );
        assert!(h.status().enabled && h.status().permission_ok);
        assert!(h.rows()[0].registered && h.rows()[0].error.is_none());
        assert!(!h.rows()[1].registered && h.rows()[1].error.is_some());
        let guard = captured.lock().unwrap();
        let (bindings, _) = guard.as_ref().unwrap();
        assert_eq!(bindings.len(), 1);
        assert_eq!(bindings[0].id, 0);
        assert_eq!(h.action(1).unwrap().0, "b");
        assert!(h.action(2).is_none());
    }

    #[test]
    fn missing_permission_disables_hotkeys_but_is_retryable() {
        let (mut h, captured) = hotkeys(|| Err(PlatformError::PermissionDenied("Accessibility")));
        h.register(&[entry("alt+h", "a")], Box::new(|_| {}));
        assert!(!h.status().enabled && !h.status().permission_ok);
        assert!(h.wants_retry());
        assert!(!h.rows()[0].registered);
        assert!(h.rows()[0]
            .error
            .as_ref()
            .unwrap()
            .contains("Accessibility"));
        assert!(captured.lock().unwrap().is_none());
    }

    #[test]
    fn other_failures_are_not_retried() {
        let (mut h, _) = hotkeys(|| Err(PlatformError::Backend("boom".into())));
        h.register(&[entry("alt+h", "a")], Box::new(|_| {}));
        assert!(!h.status().enabled && h.status().permission_ok);
        assert!(!h.wants_retry());
    }

    #[test]
    fn re_registering_drops_the_previous_registration_first() {
        let (mut h, captured) = hotkeys(|| Ok(()));
        h.register(&[entry("alt+h", "a")], Box::new(|_| {}));
        h.register(
            &[entry("alt+j", "b"), entry("alt+k", "c")],
            Box::new(|_| {}),
        );
        let guard = captured.lock().unwrap();
        assert_eq!(guard.as_ref().unwrap().0.len(), 2);
        assert_eq!(h.rows().len(), 2);
    }

    #[test]
    fn without_a_backend_nothing_is_registered() {
        let mut h = Hotkeys::new();
        h.register(&[entry("alt+h", "a")], Box::new(|_| {}));
        assert!(!h.status().enabled);
        assert!(!h.rows()[0].registered);
        assert!(!h.wants_retry());
    }
}
