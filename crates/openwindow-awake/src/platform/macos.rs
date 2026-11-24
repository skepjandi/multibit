//! IOKit power assertions, `pmset` and `ioreg`.

use super::{Backends, ClosedDisplay, Idle, Inhibitor};
use core_foundation::base::TCFType;
use core_foundation::string::{CFString, CFStringRef};
use std::process::Command;

const ASSERTION_LEVEL_ON: u32 = 255;
const REASON: &str = "OpenWindow keep-awake session";

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: CFStringRef,
        level: u32,
        name: CFStringRef,
        id: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

struct Assertion(u32);

impl Assertion {
    fn create(kind: &str) -> Result<Self, String> {
        let kind_ref = CFString::new(kind);
        let reason = CFString::new(REASON);
        let mut id = 0u32;
        // SAFETY: both CFStrings outlive the call and `id` is a valid out pointer.
        let status = unsafe {
            IOPMAssertionCreateWithName(
                kind_ref.as_concrete_TypeRef(),
                ASSERTION_LEVEL_ON,
                reason.as_concrete_TypeRef(),
                &mut id,
            )
        };
        if status == 0 {
            Ok(Self(id))
        } else {
            Err(format!(
                "IOPMAssertionCreateWithName({kind}) failed (IOReturn {status:#x})"
            ))
        }
    }
}

impl Drop for Assertion {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from a successful IOPMAssertionCreateWithName and is released once.
        unsafe { IOPMAssertionRelease(self.0) };
    }
}

#[derive(Default)]
struct Assertions {
    system: Option<Assertion>,
    display: Option<Assertion>,
}

fn sync(slot: &mut Option<Assertion>, want: bool, kind: &str) -> Result<(), String> {
    match (want, slot.is_some()) {
        (true, false) => *slot = Some(Assertion::create(kind)?),
        (false, true) => *slot = None,
        _ => {}
    }
    Ok(())
}

impl Inhibitor for Assertions {
    fn availability(&self) -> Result<(), String> {
        Ok(())
    }

    fn apply(&mut self, system: bool, display: bool) -> Result<(), String> {
        sync(&mut self.system, system, "PreventUserIdleSystemSleep")?;
        sync(&mut self.display, display, "PreventUserIdleDisplaySleep")
    }
}

/// `pmset disablesleep` is what keeps a MacBook running with the lid closed. It needs root;
/// a daemon running as the user gets the error back instead of a silent no-op.
struct Pmset;

impl ClosedDisplay for Pmset {
    fn apply(&mut self, enabled: bool) -> Result<(), String> {
        let output = Command::new("pmset")
            .args(["-a", "disablesleep", if enabled { "1" } else { "0" }])
            .output()
            .map_err(|e| format!("cannot run pmset: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first = stderr.lines().next().unwrap_or("").trim();
        Err(format!(
            "pmset disablesleep failed ({first}); closed-display mode needs the daemon to run as root"
        ))
    }
}

struct Hid;

impl Idle for Hid {
    fn idle_secs(&mut self) -> Result<u64, String> {
        let output = Command::new("ioreg")
            .args(["-c", "IOHIDSystem", "-d", "4"])
            .output()
            .map_err(|e| format!("cannot run ioreg: {e}"))?;
        parse_hid_idle(&String::from_utf8_lossy(&output.stdout))
            .ok_or_else(|| "ioreg did not report HIDIdleTime".to_string())
    }

    fn start_screensaver(&mut self) -> Result<(), String> {
        let status = Command::new("open")
            .args(["-a", "ScreenSaverEngine"])
            .status()
            .map_err(|e| format!("cannot run open: {e}"))?;
        status
            .success()
            .then_some(())
            .ok_or_else(|| "could not start ScreenSaverEngine".to_string())
    }
}

/// `"HIDIdleTime" = 1234567890` (nanoseconds) -> whole seconds.
fn parse_hid_idle(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.contains("\"HIDIdleTime\""))?;
    let nanos: u64 = line.split('=').nth(1)?.trim().parse().ok()?;
    Some(nanos / 1_000_000_000)
}

pub fn backends() -> Backends {
    Backends {
        inhibitor: Box::<Assertions>::default(),
        closed_display: Box::new(Pmset),
        idle: Box::new(Hid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hid_idle_time() {
        let text = "    |   \"HIDIdleTime\" = 4500000000\n    |   \"Other\" = 1";
        assert_eq!(parse_hid_idle(text), Some(4));
        assert_eq!(parse_hid_idle("nothing"), None);
    }

    #[test]
    fn assertions_are_created_and_released() {
        let mut a = Assertions::default();
        a.apply(true, true).unwrap();
        assert!(a.system.is_some() && a.display.is_some());
        a.apply(true, false).unwrap();
        assert!(a.system.is_some() && a.display.is_none());
        a.apply(false, false).unwrap();
        assert!(a.system.is_none());
    }
}
