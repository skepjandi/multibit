//! macOS backend: CoreGraphics for read-only listing and display geometry, the Accessibility
//! API for moving, resizing and focusing windows.
//!
//! One private symbol is used: `_AXUIElementGetWindow`, the only way to map an
//! `AXUIElement` to its `CGWindowID` (AeroSpace does the same). Everything else is public API.

use crate::{
    ChangeCallback, DisplayInfo, PlatformError, Rect, WatchGuard, WindowBackend, WindowId,
    WindowInfo,
};
use accessibility_sys::{
    kAXErrorAPIDisabled, kAXErrorSuccess, kAXValueTypeCGPoint, kAXValueTypeCGSize, AXError,
    AXIsProcessTrusted, AXObserverAddNotification, AXObserverCreate, AXObserverGetRunLoopSource,
    AXObserverRef, AXUIElementCopyAttributeValue, AXUIElementCreateApplication,
    AXUIElementCreateSystemWide, AXUIElementPerformAction, AXUIElementRef,
    AXUIElementSetAttributeValue, AXUIElementSetMessagingTimeout, AXValueCreate, AXValueGetValue,
    AXValueRef,
};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::runloop::{
    kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFRunLoop, CFRunLoopSource,
};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::display::CGDisplay;
use core_graphics::geometry::{CGPoint, CGSize};
use core_graphics::window::{
    copy_window_info, kCGNullWindowID, kCGWindowListExcludeDesktopElements, kCGWindowListOptionAll,
};
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn _AXUIElementGetWindow(element: AXUIElementRef, id: *mut u32) -> AXError;
}

const AX_TIMEOUT_SECS: f32 = 0.5;
const FALLBACK_MENU_BAR_HEIGHT: f64 = 24.0;
const MENU_BAR_LAYER: f64 = 24.0;

pub struct MacBackend;

type Dict = CFDictionary<CFString, CFType>;

fn dict_get(dict: &Dict, key: &str) -> Option<CFType> {
    dict.find(CFString::new(key)).map(|v| v.clone())
}

fn dict_number(dict: &Dict, key: &str) -> Option<f64> {
    dict_get(dict, key)?.downcast::<CFNumber>()?.to_f64()
}

fn dict_string(dict: &Dict, key: &str) -> String {
    dict_get(dict, key)
        .and_then(|v| v.downcast::<CFString>())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn cg_windows() -> Result<Vec<Dict>, PlatformError> {
    let raw = copy_window_info(
        kCGWindowListOptionAll | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    )
    .ok_or_else(|| PlatformError::Backend("CGWindowListCopyWindowInfo returned null".into()))?;
    let list: CFArray<Dict> = unsafe { CFArray::wrap_under_get_rule(raw.as_concrete_TypeRef()) };
    Ok(list.iter().map(|d| d.clone()).collect())
}

fn cg_bounds(dict: &Dict) -> Rect {
    let bounds = dict_get(dict, "kCGWindowBounds").and_then(|v| v.downcast::<CFDictionary>());
    match bounds {
        Some(b) => {
            let b: Dict = unsafe { CFDictionary::wrap_under_get_rule(b.as_concrete_TypeRef()) };
            Rect::new(
                dict_number(&b, "X").unwrap_or(0.0),
                dict_number(&b, "Y").unwrap_or(0.0),
                dict_number(&b, "Width").unwrap_or(0.0),
                dict_number(&b, "Height").unwrap_or(0.0),
            )
        }
        None => Rect::new(0.0, 0.0, 0.0, 0.0),
    }
}

// ---- Accessibility helpers -------------------------------------------------------------

/// A retained `AXUIElementRef`.
struct Element(CFType);

impl Element {
    fn application(pid: i32) -> Option<Element> {
        let raw = unsafe { AXUIElementCreateApplication(pid) };
        if raw.is_null() {
            return None;
        }
        unsafe { AXUIElementSetMessagingTimeout(raw, AX_TIMEOUT_SECS) };
        Some(Element(unsafe {
            CFType::wrap_under_create_rule(raw as CFTypeRef)
        }))
    }

    fn system_wide() -> Element {
        let raw = unsafe { AXUIElementCreateSystemWide() };
        unsafe { AXUIElementSetMessagingTimeout(raw, AX_TIMEOUT_SECS) };
        Element(unsafe { CFType::wrap_under_create_rule(raw as CFTypeRef) })
    }

    fn raw(&self) -> AXUIElementRef {
        self.0.as_CFTypeRef() as AXUIElementRef
    }

    fn attribute(&self, name: &str) -> Option<CFType> {
        let mut value: CFTypeRef = ptr::null();
        let status = unsafe {
            AXUIElementCopyAttributeValue(
                self.raw(),
                CFString::new(name).as_concrete_TypeRef(),
                &mut value,
            )
        };
        (status == kAXErrorSuccess && !value.is_null())
            .then(|| unsafe { CFType::wrap_under_create_rule(value) })
    }

    fn bool_attribute(&self, name: &str) -> Option<bool> {
        self.attribute(name)?
            .downcast::<CFBoolean>()
            .map(bool::from)
    }

    fn string_attribute(&self, name: &str) -> String {
        self.attribute(name)
            .and_then(|v| v.downcast::<CFString>())
            .map(|s| s.to_string())
            .unwrap_or_default()
    }

    fn element_attribute(&self, name: &str) -> Option<Element> {
        self.attribute(name).map(Element)
    }

    fn windows(&self) -> Vec<Element> {
        let Some(value) = self.attribute("AXWindows") else {
            return Vec::new();
        };
        let array: CFArray<CFType> =
            unsafe { CFArray::wrap_under_get_rule(value.as_CFTypeRef() as CFArrayRef) };
        array.iter().map(|w| Element((*w).clone())).collect()
    }

    fn window_id(&self) -> Option<WindowId> {
        let mut id: u32 = 0;
        let status = unsafe { _AXUIElementGetWindow(self.raw(), &mut id) };
        (status == kAXErrorSuccess && id != 0).then_some(u64::from(id))
    }

    fn position(&self) -> Option<CGPoint> {
        let value = self.attribute("AXPosition")?;
        let mut point = CGPoint::new(0.0, 0.0);
        let ok = unsafe {
            AXValueGetValue(
                value.as_CFTypeRef() as AXValueRef,
                kAXValueTypeCGPoint,
                &mut point as *mut _ as *mut c_void,
            )
        };
        ok.then_some(point)
    }

    fn size(&self) -> Option<CGSize> {
        let value = self.attribute("AXSize")?;
        let mut size = CGSize::new(0.0, 0.0);
        let ok = unsafe {
            AXValueGetValue(
                value.as_CFTypeRef() as AXValueRef,
                kAXValueTypeCGSize,
                &mut size as *mut _ as *mut c_void,
            )
        };
        ok.then_some(size)
    }

    fn set_position(&self, x: f64, y: f64) -> bool {
        let point = CGPoint::new(x, y);
        self.set_ax_value(
            "AXPosition",
            kAXValueTypeCGPoint,
            &point as *const _ as *const c_void,
        )
    }

    fn set_size(&self, width: f64, height: f64) -> bool {
        let size = CGSize::new(width, height);
        self.set_ax_value(
            "AXSize",
            kAXValueTypeCGSize,
            &size as *const _ as *const c_void,
        )
    }

    fn set_ax_value(&self, name: &str, kind: u32, data: *const c_void) -> bool {
        let value = unsafe { AXValueCreate(kind, data) };
        if value.is_null() {
            return false;
        }
        let value = unsafe { CFType::wrap_under_create_rule(value as CFTypeRef) };
        let status = unsafe {
            AXUIElementSetAttributeValue(
                self.raw(),
                CFString::new(name).as_concrete_TypeRef(),
                value.as_CFTypeRef(),
            )
        };
        status == kAXErrorSuccess
    }

    fn set_true(&self, name: &str) {
        let yes = CFBoolean::true_value();
        unsafe {
            AXUIElementSetAttributeValue(
                self.raw(),
                CFString::new(name).as_concrete_TypeRef(),
                yes.as_CFTypeRef(),
            );
        }
    }

    fn perform(&self, action: &str) {
        unsafe {
            AXUIElementPerformAction(self.raw(), CFString::new(action).as_concrete_TypeRef())
        };
    }

    fn frame(&self) -> Option<Rect> {
        let (p, s) = (self.position()?, self.size()?);
        Some(Rect::new(p.x, p.y, s.width, s.height))
    }
}

struct AxWindow {
    element: Element,
    info: WindowInfo,
}

/// Whether this process may use the Accessibility API *right now*.
///
/// `AXIsProcessTrusted` is cached per process and only refreshed through a notification that needs
/// the main run loop, which the daemon does not run, so a permission granted after the daemon
/// started would read as "not trusted" forever. A real AX call asks the system every time: it
/// fails with `kAXErrorAPIDisabled` only while the process is untrusted.
pub(crate) fn ax_trusted() -> bool {
    if unsafe { AXIsProcessTrusted() } {
        return true;
    }
    let system = Element::system_wide();
    let mut value: CFTypeRef = ptr::null();
    let status = unsafe {
        AXUIElementCopyAttributeValue(
            system.raw(),
            CFString::new("AXFocusedApplication").as_concrete_TypeRef(),
            &mut value,
        )
    };
    if !value.is_null() {
        drop(unsafe { CFType::wrap_under_create_rule(value) });
    }
    status != kAXErrorAPIDisabled
}

fn require_trust() -> Result<(), PlatformError> {
    if ax_trusted() {
        Ok(())
    } else {
        Err(PlatformError::PermissionDenied("Accessibility"))
    }
}

/// Pids that own at least one normal (layer 0) window, found without Accessibility.
fn window_owner_pids() -> Result<BTreeSet<i32>, PlatformError> {
    Ok(cg_windows()?
        .iter()
        .filter(|d| dict_number(d, "kCGWindowLayer") == Some(0.0))
        .filter_map(|d| dict_number(d, "kCGWindowOwnerPID"))
        .map(|pid| pid as i32)
        .collect())
}

fn ax_windows() -> Result<Vec<AxWindow>, PlatformError> {
    require_trust()?;
    let mut out = Vec::new();
    for pid in window_owner_pids()? {
        let Some(app) = Element::application(pid) else {
            continue;
        };
        let app_name = app.string_attribute("AXTitle");
        for element in app.windows() {
            if element.string_attribute("AXSubrole") != "AXStandardWindow"
                || element.bool_attribute("AXMinimized") == Some(true)
                || element.bool_attribute("AXFullScreen") == Some(true)
            {
                continue;
            }
            let (Some(id), Some(frame)) = (element.window_id(), element.frame()) else {
                continue;
            };
            let title = element.string_attribute("AXTitle");
            out.push(AxWindow {
                info: WindowInfo {
                    id,
                    pid: pid as u32,
                    app: app_name.clone(),
                    title,
                    frame,
                    on_screen: true,
                },
                element,
            });
        }
    }
    Ok(out)
}

impl WindowBackend for MacBackend {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        let mut windows = Vec::new();
        for dict in cg_windows()? {
            if dict_number(&dict, "kCGWindowLayer") != Some(0.0) {
                continue;
            }
            let (Some(id), Some(pid)) = (
                dict_number(&dict, "kCGWindowNumber"),
                dict_number(&dict, "kCGWindowOwnerPID"),
            ) else {
                continue;
            };
            let on_screen = dict_get(&dict, "kCGWindowIsOnscreen")
                .and_then(|v| v.downcast::<CFBoolean>())
                .map(bool::from)
                .unwrap_or(false);
            windows.push(WindowInfo {
                id: id as u64,
                pid: pid as u32,
                app: dict_string(&dict, "kCGWindowOwnerName"),
                title: dict_string(&dict, "kCGWindowName"),
                frame: cg_bounds(&dict),
                on_screen,
            });
        }
        Ok(windows)
    }

    fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        Ok(ax_windows()?.into_iter().map(|w| w.info).collect())
    }

    fn set_frames(&self, frames: &[(WindowId, Rect)]) -> Result<(), PlatformError> {
        if frames.is_empty() {
            return Ok(());
        }
        for window in ax_windows()? {
            let Some((_, rect)) = frames.iter().find(|(id, _)| *id == window.info.id) else {
                continue;
            };
            // Size, position, size: a size change can be clamped by the old position, and
            // moving first can push the window off the display edge.
            window.element.set_size(rect.width, rect.height);
            window.element.set_position(rect.x, rect.y);
            window.element.set_size(rect.width, rect.height);
        }
        Ok(())
    }

    fn focus_window(&self, id: WindowId) -> Result<(), PlatformError> {
        for window in ax_windows()? {
            if window.info.id != id {
                continue;
            }
            if let Some(app) = Element::application(window.info.pid as i32) {
                app.set_true("AXFrontmost");
            }
            window.element.perform("AXRaise");
            window.element.set_true("AXMain");
            return Ok(());
        }
        Ok(())
    }

    fn focused_window(&self) -> Result<Option<WindowId>, PlatformError> {
        require_trust()?;
        let focused = Element::system_wide()
            .element_attribute("AXFocusedApplication")
            .and_then(|app| app.element_attribute("AXFocusedWindow"))
            .and_then(|w| w.window_id());
        Ok(focused)
    }

    fn display_area(&self) -> Result<Rect, PlatformError> {
        let windows = cg_windows()?;
        Ok(usable_area(&CGDisplay::main(), &windows, true))
    }

    fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        let ids = CGDisplay::active_displays()
            .map_err(|e| PlatformError::Backend(format!("CGGetActiveDisplayList failed: {e}")))?;
        let main = CGDisplay::main().id;
        let windows = cg_windows()?;
        let mut out: Vec<DisplayInfo> = ids
            .into_iter()
            .map(|id| DisplayInfo {
                id: u64::from(id),
                primary: id == main,
                area: usable_area(&CGDisplay::new(id), &windows, id == main),
            })
            .collect();
        // Primary first, the rest in a stable left-to-right order.
        out.sort_by(|a, b| {
            b.primary
                .cmp(&a.primary)
                .then(a.area.x.total_cmp(&b.area.x))
                .then(a.area.y.total_cmp(&b.area.y))
        });
        if out.is_empty() {
            return Err(PlatformError::Backend("the OS reported no displays".into()));
        }
        Ok(out)
    }

    fn watch(&self, on_change: ChangeCallback) -> Result<WatchGuard, PlatformError> {
        require_trust()?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<()>(1);
        let thread = std::thread::Builder::new()
            .name("openwindow-ax-watch".into())
            .spawn(move || watch_loop(on_change, thread_stop, ready_tx))
            .map_err(|e| PlatformError::Backend(e.to_string()))?;
        let guard = WatchThread {
            stop,
            thread: Some(thread),
        };
        ready_rx
            .recv()
            .map_err(|_| PlatformError::Backend("the watch thread exited early".into()))?;
        Ok(WatchGuard::new(guard))
    }
}

/// The display's bounds minus its menu bar. Only the main display falls back to a fixed
/// height when no menu-bar window is found (secondary displays may have none).
fn usable_area(display: &CGDisplay, windows: &[Dict], main: bool) -> Rect {
    let bounds = display.bounds();
    let menu_bar = windows
        .iter()
        .filter(|d| dict_number(d, "kCGWindowLayer") == Some(MENU_BAR_LAYER))
        .map(cg_bounds)
        .filter(|r| {
            (r.y - bounds.origin.y).abs() < 1.0
                && r.x >= bounds.origin.x - 1.0
                && r.x < bounds.origin.x + bounds.size.width
                && r.width >= bounds.size.width - 1.0
        })
        .map(|r| r.height)
        .fold(None, |best: Option<f64>, h| {
            Some(best.map_or(h, |b| b.max(h)))
        })
        .unwrap_or(if main { FALLBACK_MENU_BAR_HEIGHT } else { 0.0 });
    Rect::new(
        bounds.origin.x,
        bounds.origin.y + menu_bar,
        bounds.size.width,
        bounds.size.height - menu_bar,
    )
}

// ---- Change notifications --------------------------------------------------------------

/// How often the watch thread re-scans for new apps, new windows and display changes. The
/// AX notifications make the common cases immediate; this catches what they cannot.
const WATCH_SCAN: Duration = Duration::from_secs(1);

struct WatchThread {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for WatchThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

const APP_NOTIFICATIONS: &[&str] = &[
    "AXWindowCreated",
    "AXFocusedWindowChanged",
    "AXMainWindowChanged",
    "AXApplicationActivated",
    "AXApplicationHidden",
    "AXApplicationShown",
];
const WINDOW_NOTIFICATIONS: &[&str] = &[
    "AXUIElementDestroyed",
    "AXWindowMiniaturized",
    "AXWindowDeminiaturized",
];

unsafe extern "C" fn observer_callback(
    _observer: AXObserverRef,
    _element: AXUIElementRef,
    _notification: CFStringRef,
    refcon: *mut c_void,
) {
    // SAFETY: refcon is the `ChangeCallback` owned by `watch_loop`, which outlives every
    // observer (they are all dropped before it).
    let callback = &*(refcon as *const ChangeCallback);
    callback();
}

/// One app's observer; dropping removes its run-loop source.
struct AppObserver {
    observer: CFType,
    source: CFRunLoopSource,
    app: Element,
    windows: BTreeSet<WindowId>,
}

impl AppObserver {
    fn new(pid: i32, refcon: *mut c_void) -> Option<AppObserver> {
        let app = Element::application(pid)?;
        let mut raw: AXObserverRef = ptr::null_mut();
        if unsafe { AXObserverCreate(pid, observer_callback, &mut raw) } != kAXErrorSuccess
            || raw.is_null()
        {
            return None;
        }
        let observer = unsafe { CFType::wrap_under_create_rule(raw as CFTypeRef) };
        let source =
            unsafe { CFRunLoopSource::wrap_under_get_rule(AXObserverGetRunLoopSource(raw)) };
        CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
        let this = AppObserver {
            observer,
            source,
            app,
            windows: BTreeSet::new(),
        };
        for name in APP_NOTIFICATIONS {
            this.subscribe(&this.app, name, refcon);
        }
        Some(this)
    }

    fn subscribe(&self, element: &Element, name: &str, refcon: *mut c_void) {
        unsafe {
            AXObserverAddNotification(
                self.observer.as_CFTypeRef() as AXObserverRef,
                element.raw(),
                CFString::new(name).as_concrete_TypeRef(),
                refcon,
            );
        }
    }

    /// Subscribe to windows that appeared since the last scan; true if there were any.
    fn scan_windows(&mut self, refcon: *mut c_void) -> bool {
        let mut changed = false;
        let mut alive = BTreeSet::new();
        for window in self.app.windows() {
            let Some(id) = window.window_id() else {
                continue;
            };
            alive.insert(id);
            if self.windows.insert(id) {
                changed = true;
                for name in WINDOW_NOTIFICATIONS {
                    self.subscribe(&window, name, refcon);
                }
            }
        }
        if alive != self.windows {
            changed = true;
            self.windows = alive;
        }
        changed
    }
}

impl Drop for AppObserver {
    fn drop(&mut self) {
        CFRunLoop::get_current().remove_source(&self.source, unsafe { kCFRunLoopCommonModes });
    }
}

fn watch_loop(on_change: ChangeCallback, stop: Arc<AtomicBool>, ready: mpsc::SyncSender<()>) {
    // The callback must outlive every observer: declared first, dropped last.
    let on_change: Box<ChangeCallback> = Box::new(on_change);
    let refcon = &*on_change as *const ChangeCallback as *mut c_void;
    let mut observers: std::collections::BTreeMap<i32, AppObserver> = Default::default();
    let mut displays: Vec<DisplayInfo> = Vec::new();
    let _ = ready.send(());
    while !stop.load(Ordering::SeqCst) {
        let mut changed = false;
        if let Ok(pids) = window_owner_pids() {
            let before = observers.len();
            observers.retain(|pid, _| pids.contains(pid));
            changed |= observers.len() != before;
            for pid in pids {
                if let std::collections::btree_map::Entry::Vacant(slot) = observers.entry(pid) {
                    if let Some(observer) = AppObserver::new(pid, refcon) {
                        slot.insert(observer);
                        changed = true;
                    }
                }
            }
            for observer in observers.values_mut() {
                changed |= observer.scan_windows(refcon);
            }
        }
        if let Ok(now) = MacBackend.displays() {
            if now != displays {
                changed |= !displays.is_empty();
                displays = now;
            }
        }
        if changed {
            on_change();
        }
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, WATCH_SCAN, false);
    }
    observers.clear();
}
