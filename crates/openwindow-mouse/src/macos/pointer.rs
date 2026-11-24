//! Pointer tuning through the IOHID system parameters (the same knob System Settings turns).
//!
//! Only the mouse acceleration curve is reachable from user space, so:
//! * acceleration off  -> curve value `-1` (what `com.apple.mouse.scaling = -1` means); the
//!   speed multiplier has no effect then and is reported once on stderr;
//! * acceleration on   -> the original curve value times `speed` (1.0 leaves it alone).
//!
//! The values are live HID parameters, not preferences: they reset at logout, and this module
//! restores the originals on [`PointerTuner::restore`] and `Drop`.

use crate::model::PointerSettings;
use core_foundation::base::TCFType;
use core_foundation::string::{CFString, CFStringRef};
use std::sync::Once;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn NXOpenEventStatus() -> u32;
    fn NXCloseEventStatus(handle: u32);
    fn IOHIDGetAccelerationWithKey(handle: u32, key: CFStringRef, acceleration: *mut f64) -> i32;
    fn IOHIDSetAccelerationWithKey(handle: u32, key: CFStringRef, acceleration: f64) -> i32;
}

/// `kIOHIDMouseAccelerationType`.
const MOUSE_ACCELERATION_KEY: &str = "HIDMouseAcceleration";
/// System default curve (`com.apple.mouse.scaling` = 0.6875) used as the base when the
/// system value itself is "off".
const DEFAULT_CURVE: f64 = 0.6875;
const MAX_CURVE: f64 = 20.0;

#[derive(Debug, thiserror::Error)]
enum PointerError {
    #[error("cannot open the IOHID system connection")]
    Open,
    #[error("IOHID {op} failed with kern_return {code}")]
    Call { op: &'static str, code: i32 },
}

/// The curve value to set, or `None` to leave the system value as it was.
fn target_curve(original: f64, settings: &PointerSettings) -> Option<f64> {
    if !settings.acceleration {
        return Some(-1.0);
    }
    if (settings.speed - 1.0).abs() < f64::EPSILON {
        return None;
    }
    let base = if original > 0.0 {
        original
    } else {
        DEFAULT_CURVE
    };
    Some((base * settings.speed).clamp(f64::MIN_POSITIVE, MAX_CURVE))
}

struct Connection(u32);

impl Connection {
    fn open() -> Result<Self, PointerError> {
        // SAFETY: plain IOKit call without arguments; 0 means failure.
        let handle = unsafe { NXOpenEventStatus() };
        if handle == 0 {
            Err(PointerError::Open)
        } else {
            Ok(Self(handle))
        }
    }

    fn get(&self) -> Result<f64, PointerError> {
        let key = CFString::new(MOUSE_ACCELERATION_KEY);
        let mut value = 0.0;
        // SAFETY: `key` outlives the call and `value` is a valid out pointer.
        let code =
            unsafe { IOHIDGetAccelerationWithKey(self.0, key.as_concrete_TypeRef(), &mut value) };
        if code == 0 {
            Ok(value)
        } else {
            Err(PointerError::Call { op: "get", code })
        }
    }

    fn set(&self, value: f64) -> Result<(), PointerError> {
        let key = CFString::new(MOUSE_ACCELERATION_KEY);
        // SAFETY: `key` outlives the call.
        let code = unsafe { IOHIDSetAccelerationWithKey(self.0, key.as_concrete_TypeRef(), value) };
        if code == 0 {
            Ok(())
        } else {
            Err(PointerError::Call { op: "set", code })
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: the handle came from `NXOpenEventStatus` and is closed once.
        unsafe { NXCloseEventStatus(self.0) };
    }
}

#[derive(Default)]
pub struct PointerTuner {
    /// The system value before the first change; `Some` while we have changed it.
    original: Option<f64>,
}

impl PointerTuner {
    pub fn apply(&mut self, settings: &PointerSettings) -> Result<(), String> {
        self.try_apply(settings).map_err(|e| e.to_string())
    }

    fn try_apply(&mut self, settings: &PointerSettings) -> Result<(), PointerError> {
        let connection = Connection::open()?;
        let original = match self.original {
            Some(value) => value,
            None => connection.get()?,
        };
        match target_curve(original, settings) {
            Some(value) => {
                connection.set(value)?;
                self.original = Some(original);
                warn_speed_ignored(settings);
            }
            None => {
                if self.original.take().is_some() {
                    connection.set(original)?;
                }
            }
        }
        Ok(())
    }

    /// Puts the system value back; safe to call repeatedly.
    pub fn restore(&mut self) {
        let Some(original) = self.original.take() else {
            return;
        };
        let restored = Connection::open().and_then(|c| c.set(original));
        if let Err(err) = restored {
            eprintln!("openwindow-mouse: cannot restore the pointer acceleration: {err}");
            self.original = Some(original);
        }
    }
}

impl Drop for PointerTuner {
    fn drop(&mut self) {
        self.restore();
    }
}

fn warn_speed_ignored(settings: &PointerSettings) {
    static ONCE: Once = Once::new();
    if !settings.acceleration && (settings.speed - 1.0).abs() > f64::EPSILON {
        ONCE.call_once(|| {
            eprintln!(
                "openwindow-mouse: pointer speed has no effect while acceleration is off \
                 (macOS exposes only the acceleration curve)"
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(acceleration: bool, speed: f64) -> PointerSettings {
        PointerSettings {
            acceleration,
            speed,
        }
    }

    #[test]
    fn defaults_leave_the_system_alone() {
        assert_eq!(target_curve(0.6875, &settings(true, 1.0)), None);
    }

    #[test]
    fn acceleration_off_sets_minus_one() {
        assert_eq!(target_curve(0.6875, &settings(false, 1.0)), Some(-1.0));
        assert_eq!(target_curve(0.6875, &settings(false, 3.0)), Some(-1.0));
    }

    #[test]
    fn speed_scales_the_original_curve() {
        assert_eq!(target_curve(0.5, &settings(true, 2.0)), Some(1.0));
        assert_eq!(
            target_curve(-1.0, &settings(true, 2.0)),
            Some(DEFAULT_CURVE * 2.0)
        );
        assert_eq!(target_curve(5.0, &settings(true, 10.0)), Some(MAX_CURVE));
    }
}
