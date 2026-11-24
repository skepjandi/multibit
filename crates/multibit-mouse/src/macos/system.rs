//! Small system queries and switches: pointer freeze and the natural-scrolling preference.

use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::display::CGAssociateMouseAndMouseCursorPosition;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

extern "C" {
    static kCFPreferencesAnyApplication: CFStringRef;
    fn CFPreferencesCopyAppValue(key: CFStringRef, application: CFStringRef) -> *const c_void;
}

/// Whether this module currently has the pointer detached from the mouse.
static FROZEN: AtomicBool = AtomicBool::new(false);

/// Detaches (`true`) or re-attaches the pointer to mouse movement. Idempotent; only touches the
/// system when the state changes so a pointer frozen by something else is never released.
pub fn set_pointer_frozen(frozen: bool) {
    if FROZEN.swap(frozen, Ordering::SeqCst) == frozen {
        return;
    }
    // SAFETY: plain CoreGraphics call; connected = !frozen.
    unsafe { CGAssociateMouseAndMouseCursorPosition(i32::from(!frozen)) };
}

/// The "Natural scrolling" preference (`com.apple.swipescrolldirection`, on by default).
pub fn natural_scrolling() -> bool {
    let key = CFString::new("com.apple.swipescrolldirection");
    // SAFETY: both CFStrings are valid; the result follows the create rule or is null.
    let value = unsafe {
        let raw =
            CFPreferencesCopyAppValue(key.as_concrete_TypeRef(), kCFPreferencesAnyApplication);
        if raw.is_null() {
            return true;
        }
        CFType::wrap_under_create_rule(raw)
    };
    value.downcast::<CFBoolean>().map_or(true, bool::from)
}
