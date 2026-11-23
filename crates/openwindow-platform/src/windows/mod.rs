//! Windows 10/11 backend (Win32): window enumeration, tiling moves, focus, monitors and
//! global hotkeys. Pure decisions live in `win_logic.rs` (unit-tested on every OS).
//!
//! DPI: the process is switched to per-monitor-v2 awareness once, before the first
//! coordinate is read, so every rect (windows and monitors) is in physical pixels of the
//! virtual desktop and consistent with `SetWindowPos`. If the host binary already declares
//! an awareness in its manifest, the call fails harmlessly and the manifest value is kept.

mod hotkeys;
#[path = "../win_logic.rs"]
mod logic;

use std::ffi::c_void;
use std::sync::Once;

use windows::core::{HRESULT, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
    QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
    SetForegroundWindow, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, GW_OWNER,
    SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SW_RESTORE, WS_CAPTION, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_THICKFRAME,
};

use crate::{DisplayInfo, PlatformError, Rect, WindowBackend, WindowId, WindowInfo};
use logic::{PixelRect, WindowFlags};

pub use hotkeys::WindowsHotkeys;

fn backend_err(what: &str, e: impl std::fmt::Display) -> PlatformError {
    PlatformError::Backend(format!("{what}: {e}"))
}

fn ensure_dpi_awareness() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: plain FFI call with a constant context. Failure means the awareness was
        // already fixed (manifest or earlier call), which is fine.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    });
}

fn hwnd_from_id(id: WindowId) -> HWND {
    HWND(id as usize as *mut c_void)
}

fn id_from_hwnd(hwnd: HWND) -> WindowId {
    hwnd.0 as usize as u64
}

fn px(r: RECT) -> PixelRect {
    PixelRect::new(r.left, r.top, r.right, r.bottom)
}

/// Closes a process handle on drop.
struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful OpenProcess and is closed exactly once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn exe_path(pid: u32) -> Option<String> {
    // SAFETY: OpenProcess/QueryFullProcessImageNameW with a buffer whose length is passed in.
    unsafe {
        let handle = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn window_rect(hwnd: HWND) -> Option<PixelRect> {
    let mut r = RECT::default();
    // SAFETY: `r` is a valid out pointer.
    unsafe { GetWindowRect(hwnd, &mut r).ok()? };
    Some(px(r))
}

/// The visible frame (without the invisible resize borders); falls back to `GetWindowRect`.
fn visible_rect(hwnd: HWND) -> Option<PixelRect> {
    let mut r = RECT::default();
    // SAFETY: the attribute writes exactly one RECT into `r`.
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
    };
    if ok {
        Some(px(r))
    } else {
        window_rect(hwnd)
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: DWMWA_CLOAKED writes one DWORD.
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
    };
    ok && cloaked != 0
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: the slice is a valid writable buffer.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn window_title(hwnd: HWND) -> String {
    // SAFETY: buffer sized from GetWindowTextLengthW (+1 for the terminator).
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

fn monitor_rect(hwnd: HWND) -> Option<PixelRect> {
    // SAFETY: MONITORINFO is initialised with its size as required.
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(mon, &mut info)
            .as_bool()
            .then(|| px(info.rcMonitor))
    }
}

struct Probe {
    hwnd: HWND,
    pid: u32,
    flags: WindowFlags,
}

fn probe(hwnd: HWND, own_pid: u32) -> Probe {
    // SAFETY: every call below takes a plain window handle and reads state; stale handles
    // simply yield zero/false.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let has_caption = style & WS_CAPTION.0 == WS_CAPTION.0;
        let exe = exe_path(pid)
            .map(|p| logic::exe_name(&p).to_string())
            .unwrap_or_default();
        let fullscreen_cover = match (window_rect(hwnd), monitor_rect(hwnd)) {
            (Some(w), Some(m)) => logic::is_fullscreen_cover(w, m, has_caption),
            _ => false,
        };
        Probe {
            hwnd,
            pid,
            flags: WindowFlags {
                visible: IsWindowVisible(hwnd).as_bool(),
                cloaked: is_cloaked(hwnd),
                minimized: IsIconic(hwnd).as_bool(),
                maximized: IsZoomed(hwnd).as_bool(),
                tool_window: ex & WS_EX_TOOLWINDOW.0 != 0,
                app_window: ex & WS_EX_APPWINDOW.0 != 0,
                no_activate: ex & WS_EX_NOACTIVATE.0 != 0,
                has_caption,
                has_thick_frame: style & WS_THICKFRAME.0 != 0,
                has_owner: GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid()),
                own_process: pid == own_pid,
                fullscreen_cover,
                class_name: class_name(hwnd),
                exe,
                title: window_title(hwnd),
            },
        }
    }
}

unsafe extern "system" fn collect_hwnd(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    // SAFETY: lparam is the `&mut Vec<HWND>` passed by `top_level_windows`.
    let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
    out.push(hwnd);
    true.into()
}

/// Top-level windows, front to back.
fn top_level_windows() -> Result<Vec<HWND>, PlatformError> {
    let mut out: Vec<HWND> = Vec::new();
    // SAFETY: the callback only touches the Vec behind lparam, which outlives the call.
    unsafe {
        EnumWindows(
            Some(collect_hwnd),
            LPARAM(&mut out as *mut Vec<HWND> as isize),
        )
        .map_err(|e| backend_err("EnumWindows", e))?;
    }
    Ok(out)
}

fn collect(filter: fn(&WindowFlags) -> bool) -> Result<Vec<WindowInfo>, PlatformError> {
    ensure_dpi_awareness();
    // SAFETY: trivial getter.
    let own_pid = unsafe { GetCurrentProcessId() };
    let mut out = Vec::new();
    for hwnd in top_level_windows()? {
        let p = probe(hwnd, own_pid);
        if !filter(&p.flags) {
            continue;
        }
        let Some(frame) = visible_rect(hwnd) else {
            continue;
        };
        out.push(WindowInfo {
            id: id_from_hwnd(p.hwnd),
            pid: p.pid,
            app: p.flags.exe.clone(),
            title: p.flags.title.clone(),
            frame: logic::rect_from_pixels(frame),
            on_screen: !p.flags.minimized,
        });
    }
    Ok(out)
}

fn move_one(hwnd: HWND, target: Rect) -> Result<(), PlatformError> {
    // SAFETY: Win32 calls on a window handle; failures are reported via Result/BOOL.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool()
            || IsIconic(hwnd).as_bool()
            || IsHungAppWindow(hwnd).as_bool()
        {
            return Ok(());
        }
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        // Two passes: after the first move the window may have changed monitor (DPI change
        // alters the invisible borders) or clamped its size, so re-measure and correct once.
        for _ in 0..2 {
            let (Some(win), Some(vis)) = (window_rect(hwnd), visible_rect(hwnd)) else {
                return Ok(());
            };
            if logic::frame_matches(target, vis) {
                return Ok(());
            }
            let o = logic::outer_rect_for_visible(target, win, vis);
            if let Err(e) = SetWindowPos(hwnd, None, o.left, o.top, o.width(), o.height(), flags) {
                // Elevated (UIPI) windows refuse to be moved: leave them alone silently.
                if e.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) {
                    return Ok(());
                }
                return Err(backend_err("SetWindowPos", e));
            }
        }
    }
    Ok(())
}

fn press_alt() {
    // SAFETY: synthesizes an Alt tap, which lifts the foreground lock for this process.
    unsafe {
        keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_EXTENDEDKEY, 0);
        keybd_event(
            VK_MENU.0 as u8,
            0,
            KEYBD_EVENT_FLAGS(KEYEVENTF_EXTENDEDKEY.0 | KEYEVENTF_KEYUP.0),
            0,
        );
    }
}

fn force_foreground(hwnd: HWND) -> bool {
    // SAFETY: Win32 foreground APIs on valid-or-stale handles; thread attachment is undone.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if GetForegroundWindow() == hwnd {
            return true;
        }
        let this_thread = GetCurrentThreadId();
        let fg = GetForegroundWindow();
        let fg_thread = if fg.is_invalid() {
            0
        } else {
            GetWindowThreadProcessId(fg, None)
        };
        let attached = fg_thread != 0
            && fg_thread != this_thread
            && AttachThreadInput(this_thread, fg_thread, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let mut ok = SetForegroundWindow(hwnd).as_bool();
        if !ok {
            press_alt();
            ok = SetForegroundWindow(hwnd).as_bool();
        }
        if attached {
            let _ = AttachThreadInput(this_thread, fg_thread, false);
        }
        ok || GetForegroundWindow() == hwnd
    }
}

unsafe extern "system" fn collect_monitor(
    mon: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> windows::core::BOOL {
    // SAFETY: lparam is the `&mut Vec<DisplayInfo>` passed by `monitors`.
    let out = unsafe { &mut *(lparam.0 as *mut Vec<DisplayInfo>) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` has cbSize set.
    if unsafe { GetMonitorInfoW(mon, &mut info) }.as_bool() {
        out.push(DisplayInfo {
            id: mon.0 as usize as u64,
            primary: info.dwFlags & 1 != 0, // MONITORINFOF_PRIMARY
            area: logic::rect_from_pixels(px(info.rcWork)),
        });
    }
    true.into()
}

/// All monitors, primary first. `area` is the work area (taskbar excluded).
fn monitors() -> Result<Vec<DisplayInfo>, PlatformError> {
    ensure_dpi_awareness();
    let mut out: Vec<DisplayInfo> = Vec::new();
    // SAFETY: the callback only touches the Vec behind lparam, which outlives the call.
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM(&mut out as *mut Vec<DisplayInfo> as isize),
        )
    };
    if !ok.as_bool() || out.is_empty() {
        return Err(PlatformError::Backend(
            "EnumDisplayMonitors found no monitors".into(),
        ));
    }
    out.sort_by_key(|d| !d.primary);
    Ok(out)
}

pub struct WindowsBackend;

impl WindowBackend for WindowsBackend {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        collect(logic::is_listed)
    }

    fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
        collect(logic::is_managed)
    }

    fn set_frames(&self, frames: &[(WindowId, Rect)]) -> Result<(), PlatformError> {
        ensure_dpi_awareness();
        let mut first_err = None;
        for (id, rect) in frames {
            if let Err(e) = move_one(hwnd_from_id(*id), *rect) {
                first_err.get_or_insert(e);
            }
        }
        first_err.map_or(Ok(()), Err)
    }

    fn focus_window(&self, id: WindowId) -> Result<(), PlatformError> {
        let hwnd = hwnd_from_id(id);
        // SAFETY: trivial validity query.
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return Err(PlatformError::Backend(format!(
                "window {id} no longer exists"
            )));
        }
        if force_foreground(hwnd) {
            Ok(())
        } else {
            Err(PlatformError::Backend(format!(
                "Windows refused to focus window {id} (foreground lock or elevated window)"
            )))
        }
    }

    fn focused_window(&self) -> Result<Option<WindowId>, PlatformError> {
        ensure_dpi_awareness();
        // SAFETY: trivial getters.
        let (hwnd, own_pid) = unsafe { (GetForegroundWindow(), GetCurrentProcessId()) };
        if hwnd.is_invalid() {
            return Ok(None);
        }
        let p = probe(hwnd, own_pid);
        Ok(logic::is_managed(&p.flags).then(|| id_from_hwnd(hwnd)))
    }

    fn display_area(&self) -> Result<Rect, PlatformError> {
        monitors()?
            .into_iter()
            .next()
            .map(|d| d.area)
            .ok_or_else(|| PlatformError::Backend("no primary monitor".into()))
    }

    fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        monitors()
    }
}
