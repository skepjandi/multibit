//! Helpers shared by the Linux backends.

use crate::{DisplayInfo, PlatformError, Rect};
use std::time::Duration;

pub(super) const IPC_TIMEOUT: Duration = Duration::from_secs(3);

/// Round a layout coordinate to the integer pixel the compositor/X server expects.
pub(super) fn px(value: f64) -> i64 {
    value.round() as i64
}

pub(super) fn backend_err(context: &str, err: impl std::fmt::Display) -> PlatformError {
    PlatformError::Backend(format!("{context}: {err}"))
}

/// Compositors/X have no single "primary" notion that is always set: prefer the display at
/// the origin, then the first one. Exactly one display ends up `primary`.
pub(super) fn mark_primary(displays: &mut [DisplayInfo]) {
    let index = displays
        .iter()
        .position(|d| d.primary)
        .or_else(|| {
            displays
                .iter()
                .position(|d| d.area.x == 0.0 && d.area.y == 0.0)
        })
        .unwrap_or(0);
    for (i, display) in displays.iter_mut().enumerate() {
        display.primary = i == index;
    }
}

pub(super) fn primary_area(displays: &[DisplayInfo]) -> Result<Rect, PlatformError> {
    displays
        .iter()
        .find(|d| d.primary)
        .or_else(|| displays.first())
        .map(|d| d.area)
        .ok_or_else(|| PlatformError::Backend("the display server reports no displays".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(id: u64, x: f64, primary: bool) -> DisplayInfo {
        DisplayInfo {
            id,
            primary,
            area: Rect::new(x, 0.0, 100.0, 100.0),
        }
    }

    #[test]
    fn primary_prefers_flagged_then_origin_then_first() {
        let mut d = vec![display(1, 0.0, false), display(2, 100.0, true)];
        mark_primary(&mut d);
        assert_eq!(d.iter().filter(|d| d.primary).count(), 1);
        assert!(d[1].primary);

        let mut d = vec![display(1, 500.0, false), display(2, 0.0, false)];
        mark_primary(&mut d);
        assert!(d[1].primary);

        let mut d = vec![display(1, 500.0, false), display(2, 900.0, false)];
        mark_primary(&mut d);
        assert!(d[0].primary);
    }

    #[test]
    fn primary_area_errors_without_displays() {
        assert!(primary_area(&[]).is_err());
    }
}
