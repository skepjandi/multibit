//! macOS TCC permissions: check without prompting, request with the system prompt, and deep
//! links into System Settings.

use super::{Permission, PermissionError, PermissionState};
use accessibility_sys::{kAXTrustedCheckOptionPrompt, AXIsProcessTrusted};
use block2::RcBlock;
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::{CFString, CFStringRef};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{class, msg_send};
use std::ffi::c_void;
use std::process::Command;

pub const CATALOG: &[Permission] = &[
    Permission {
        id: "accessibility",
        name: "Accessibility",
        description: "Lets MultiBit see, move and resize other apps' windows, and tap the mouse.",
        required_for: &[
            "Tiling and global hotkeys",
            "Mouse customization",
            "Menu bar manager",
        ],
        optional: false,
    },
    Permission {
        id: "input_monitoring",
        name: "Input Monitoring",
        description: "Lets MultiBit read key presses so it can remap them.",
        required_for: &["Keyboard remapping"],
        optional: false,
    },
    Permission {
        id: "screen_recording",
        name: "Screen Recording",
        description: "Lets MultiBit read window titles and capture menu bar item icons. \
                      It never records your screen.",
        required_for: &["Menu bar manager previews", "Window titles"],
        optional: false,
    },
    Permission {
        id: "microphone",
        name: "Microphone",
        description: "macOS treats every audio input, including a loopback device such as \
                      BlackHole, as a microphone. The equalizer reads from that device.",
        required_for: &["System-wide equalizer"],
        optional: true,
    },
    Permission {
        id: "automation",
        name: "Automation (System Events)",
        description: "Lets mouse button remaps open Notification Center and Control Center.",
        required_for: &["Mouse actions: Notification Center, Control Center"],
        optional: true,
    },
];

const SETTINGS_PREFIX: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_";

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOHIDCheckAccess(request_type: u32) -> u32;
    fn IOHIDRequestAccess(request_type: u32) -> bool;
}
const IOHID_REQUEST_LISTEN_EVENT: u32 = 1;
const IOHID_ACCESS_GRANTED: u32 = 0;
const IOHID_ACCESS_DENIED: u32 = 1;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    fn AECreateDesc(type_code: u32, data: *const c_void, size: isize, out: *mut AeDesc) -> i32;
    fn AEDisposeDesc(desc: *mut AeDesc) -> i32;
    fn AEDeterminePermissionToAutomateTarget(
        target: *const AeDesc,
        class: u32,
        id: u32,
        ask_user: bool,
    ) -> i32;
}

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}

#[repr(C)]
struct AeDesc {
    descriptor_type: u32,
    data_handle: *mut c_void,
}

const TYPE_APPLICATION_BUNDLE_ID: u32 = u32::from_be_bytes(*b"bund");
const TYPE_WILDCARD: u32 = u32::from_be_bytes(*b"****");
const SYSTEM_EVENTS: &str = "com.apple.systemevents";
const AE_PROC_NOT_FOUND: i32 = -600;
const AE_EVENT_NOT_PERMITTED: i32 = -1743;
const AE_WOULD_REQUIRE_CONSENT: i32 = -1744;

const AV_AUTHORIZED: isize = 3;
const AV_NOT_DETERMINED: isize = 0;

/// Run `<this executable> --permission-probe` and read its answer; the child has no stale
/// cache. Gives up after a few seconds so a stuck OS call cannot stall the daemon.
pub fn probe() -> Option<std::collections::BTreeMap<String, PermissionState>> {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let mut child = Command::new(std::env::current_exe().ok()?)
        .arg("--permission-probe")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return None,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    serde_json::from_str(&out).ok()
}

pub fn state(id: &str) -> PermissionState {
    match id {
        "accessibility" => bool_state(unsafe { AXIsProcessTrusted() }),
        "input_monitoring" => match unsafe { IOHIDCheckAccess(IOHID_REQUEST_LISTEN_EVENT) } {
            IOHID_ACCESS_GRANTED => PermissionState::Granted,
            IOHID_ACCESS_DENIED => PermissionState::Denied,
            _ => PermissionState::NotDetermined,
        },
        // The OS cannot tell "refused" from "never asked" here.
        "screen_recording" => bool_state(unsafe { CGPreflightScreenCaptureAccess() }),
        "microphone" => microphone_state(),
        "automation" => automation_state(false),
        _ => PermissionState::Unknown,
    }
}

pub fn request(id: &str) -> Result<PermissionState, PermissionError> {
    match id {
        "accessibility" => {
            let key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
            let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
            // Returns the current trust; the prompt itself is asynchronous.
            let trusted =
                unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef().cast()) };
            return Ok(bool_state(trusted));
        }
        "input_monitoring" => {
            unsafe { IOHIDRequestAccess(IOHID_REQUEST_LISTEN_EVENT) };
        }
        "screen_recording" => {
            unsafe { CGRequestScreenCaptureAccess() };
        }
        "microphone" => request_microphone(),
        "automation" => {
            // Launches System Events if needed, so the target is running when asking.
            run_osascript(r#"tell application "System Events" to count processes"#)?;
            return Ok(automation_state(false));
        }
        _ => return Err(PermissionError::Unknown(id.to_string())),
    }
    Ok(state(id))
}

pub fn open_settings(id: &str) -> Result<(), PermissionError> {
    let pane = match id {
        "accessibility" => "Accessibility",
        "input_monitoring" => "ListenEvent",
        "screen_recording" => "ScreenCapture",
        "microphone" => "Microphone",
        "automation" => "Automation",
        _ => return Err(PermissionError::Unknown(id.to_string())),
    };
    let status = Command::new("/usr/bin/open")
        .arg(format!("{SETTINGS_PREFIX}{pane}"))
        .status()
        .map_err(|e| PermissionError::Failed(format!("cannot run open: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(PermissionError::Failed(format!(
            "open exited with {status}"
        )))
    }
}

fn bool_state(granted: bool) -> PermissionState {
    if granted {
        PermissionState::Granted
    } else {
        PermissionState::Denied
    }
}

/// `AVMediaTypeAudio`.
fn audio_media_type() -> CFString {
    CFString::new("soun")
}

fn microphone_state() -> PermissionState {
    let Some(class) = AnyClass::get(c"AVCaptureDevice") else {
        return PermissionState::Unknown;
    };
    let media = audio_media_type();
    let media_ptr = media.as_concrete_TypeRef() as CFStringRef as *const AnyObject;
    // SAFETY: `authorizationStatusForMediaType:` takes an NSString (toll-free bridged with
    // CFString, kept alive by `media`) and returns an NSInteger.
    let status: isize = unsafe { msg_send![class, authorizationStatusForMediaType: media_ptr] };
    match status {
        AV_AUTHORIZED => PermissionState::Granted,
        AV_NOT_DETERMINED => PermissionState::NotDetermined,
        _ => PermissionState::Denied,
    }
}

fn request_microphone() {
    if microphone_state() != PermissionState::NotDetermined {
        return;
    }
    let media = audio_media_type();
    let media_ptr = media.as_concrete_TypeRef() as CFStringRef as *const AnyObject;
    // The result is read back through `state`; the block only has to exist.
    let block = RcBlock::new(|_granted: Bool| {});
    // SAFETY: the selector takes an NSString and a `void (^)(BOOL)` block, returns void.
    let _: () = unsafe {
        msg_send![
            class!(AVCaptureDevice),
            requestAccessForMediaType: media_ptr,
            completionHandler: &*block
        ]
    };
}

/// With `ask` false this never shows a prompt. System Events not running reads as unknown.
fn automation_state(ask: bool) -> PermissionState {
    let mut target = AeDesc {
        descriptor_type: 0,
        data_handle: std::ptr::null_mut(),
    };
    let bundle = SYSTEM_EVENTS.as_bytes();
    // SAFETY: `bundle` outlives the call; AECreateDesc copies it. The descriptor is disposed below.
    let created = unsafe {
        AECreateDesc(
            TYPE_APPLICATION_BUNDLE_ID,
            bundle.as_ptr().cast(),
            bundle.len() as isize,
            &mut target,
        )
    };
    if created != 0 {
        return PermissionState::Unknown;
    }
    // SAFETY: `target` was initialised by AECreateDesc.
    let code = unsafe {
        AEDeterminePermissionToAutomateTarget(&target, TYPE_WILDCARD, TYPE_WILDCARD, ask)
    };
    // SAFETY: matches the AECreateDesc above.
    unsafe { AEDisposeDesc(&mut target) };
    match code {
        0 => PermissionState::Granted,
        AE_EVENT_NOT_PERMITTED => PermissionState::Denied,
        AE_WOULD_REQUIRE_CONSENT => PermissionState::NotDetermined,
        AE_PROC_NOT_FOUND => PermissionState::Unknown,
        _ => PermissionState::Unknown,
    }
}

fn run_osascript(script: &str) -> Result<(), PermissionError> {
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .output()
        .map_err(|e| PermissionError::Failed(format!("cannot run osascript: {e}")))?;
    // A refusal is a state the caller re-reads, not a failure of this request.
    if !output.status.success() && output.stderr.is_empty() {
        return Err(PermissionError::Failed("osascript failed".into()));
    }
    Ok(())
}
