//! Application lookups: the running GUI apps (for the per-app profile picker) and the frontmost
//! app's bundle id (for per-app settings).
//!
//! The frontmost app is read from the window server's z-order (topmost normal-layer window's
//! owner) rather than `NSWorkspace.frontmostApplication`, which only updates while the main
//! run loop spins and the daemon has none.

use crate::backend::RunningApp;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_graphics::display::CGDisplay;
use core_graphics::window::{
    kCGWindowLayer, kCGWindowListExcludeDesktopElements, kCGWindowListOptionOnScreenOnly,
    kCGWindowOwnerPID,
};
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Regular (Dock-visible) applications with a bundle id, sorted by name.
pub fn running_apps() -> Vec<RunningApp> {
    objc2::rc::autoreleasepool(|_| collect_running_apps())
}

fn collect_running_apps() -> Vec<RunningApp> {
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    let mut out: Vec<RunningApp> = apps
        .iter()
        .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter_map(|app| {
            let bundle_id = app.bundleIdentifier()?.to_string();
            let name = app
                .localizedName()
                .map_or_else(|| bundle_id.clone(), |n| n.to_string());
            Some(RunningApp { bundle_id, name })
        })
        .collect();
    out.sort_by_cached_key(|a| (a.name.to_lowercase(), a.bundle_id.clone()));
    out.dedup_by(|a, b| a.bundle_id == b.bundle_id);
    out
}

fn dict_i64(dict: &CFDictionary<CFString, CFType>, key: &CFString) -> Option<i64> {
    dict.find(key)?.downcast::<CFNumber>()?.to_i64()
}

/// Bundle id of the app owning the topmost normal window, if it can be determined.
pub fn query_frontmost() -> Option<String> {
    objc2::rc::autoreleasepool(|_| frontmost_bundle())
}

fn frontmost_bundle() -> Option<String> {
    let windows = CGDisplay::window_list_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        None,
    )?;
    // SAFETY: both are constant CFString globals owned by CoreGraphics.
    let (layer_key, pid_key) = unsafe {
        (
            CFString::wrap_under_get_rule(kCGWindowLayer),
            CFString::wrap_under_get_rule(kCGWindowOwnerPID),
        )
    };
    for item in windows.iter() {
        // SAFETY: the window list holds CFDictionaries; the get rule retains for our use.
        let dict = unsafe {
            CFDictionary::<CFString, CFType>::wrap_under_get_rule(*item as CFDictionaryRef)
        };
        if dict_i64(&dict, &layer_key) != Some(0) {
            continue;
        }
        let pid = i32::try_from(dict_i64(&dict, &pid_key)?).ok()?;
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        return app.bundleIdentifier().map(|id| id.to_string());
    }
    None
}

/// Cache of the frontmost app, refreshed by a poller thread; readers compare `generation` to
/// notice changes without cloning the id on every event.
#[derive(Default)]
pub struct Frontmost {
    generation: AtomicU64,
    bundle: Mutex<Option<String>>,
}

impl Frontmost {
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn bundle(&self) -> Option<String> {
        self.bundle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn refresh(&self) {
        let current = query_frontmost();
        let mut bundle = self.bundle.lock().unwrap_or_else(|e| e.into_inner());
        if *bundle != current {
            *bundle = current;
            self.generation.fetch_add(1, Ordering::Release);
        }
    }

    pub fn clear(&self) {
        let mut bundle = self.bundle.lock().unwrap_or_else(|e| e.into_inner());
        if bundle.take().is_some() {
            self.generation.fetch_add(1, Ordering::Release);
        }
    }
}
