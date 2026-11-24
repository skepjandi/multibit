//! Pure, OS-independent logic of the Windows backend: key-code mapping, the "is this a
//! tileable window" predicate, DWM frame-border compensation and rect conversion.
//!
//! This file has no Win32 dependency so it is unit-tested on every OS. The Windows backend
//! includes it with `#[path]`; `tests/win_logic.rs` includes it on every host.

use crate::Rect;

/// `MOD_*` flags of `RegisterHotKey`.
pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

/// Highest hotkey id an application may pass to `RegisterHotKey` (0xC000+ is for DLLs).
pub const MAX_HOTKEY_ID: u32 = 0xBFFF;

/// Combined `MOD_*` flags for a chord; always includes `MOD_NOREPEAT`.
pub fn modifier_flags(ctrl: bool, alt: bool, shift: bool, win: bool) -> u32 {
    let mut flags = MOD_NOREPEAT;
    if ctrl {
        flags |= MOD_CONTROL;
    }
    if alt {
        flags |= MOD_ALT;
    }
    if shift {
        flags |= MOD_SHIFT;
    }
    if win {
        flags |= MOD_WIN;
    }
    flags
}

/// Virtual-key code for a normalized chord key name (see `Chord::key`).
///
/// Punctuation keys map to the `VK_OEM_*` codes, which are layout dependent (US layout
/// positions); letters and digits are layout independent.
pub fn vk_for_key(key: &str) -> Option<u32> {
    let bytes = key.as_bytes();
    if bytes.len() == 1 {
        let c = bytes[0];
        if c.is_ascii_lowercase() {
            return Some(u32::from(c.to_ascii_uppercase())); // VK_A..VK_Z == 'A'..'Z'
        }
        if c.is_ascii_digit() {
            return Some(u32::from(c)); // VK_0..VK_9 == '0'..'9'
        }
    }
    if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1); // VK_F1 == 0x70
        }
    }
    Some(match key {
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "space" => 0x20,
        "return" => 0x0D,
        "tab" => 0x09,
        "escape" => 0x1B,
        "backspace" => 0x08,
        "semicolon" => 0xBA, // VK_OEM_1
        "equal" => 0xBB,     // VK_OEM_PLUS
        "comma" => 0xBC,     // VK_OEM_COMMA
        "minus" => 0xBD,     // VK_OEM_MINUS
        "period" => 0xBE,    // VK_OEM_PERIOD
        "slash" => 0xBF,     // VK_OEM_2
        "grave" => 0xC0,     // VK_OEM_3
        "lbracket" => 0xDB,  // VK_OEM_4
        "backslash" => 0xDC, // VK_OEM_5
        "rbracket" => 0xDD,  // VK_OEM_6
        "quote" => 0xDE,     // VK_OEM_7
        _ => return None,
    })
}

/// Integer pixel rectangle with exclusive right/bottom, like Win32 `RECT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// Convert a Win32 rect to the engine's float `Rect` (x, y, width, height).
pub fn rect_from_pixels(r: PixelRect) -> Rect {
    Rect::new(
        f64::from(r.left),
        f64::from(r.top),
        f64::from(r.width().max(0)),
        f64::from(r.height().max(0)),
    )
}

/// Window rect (what `SetWindowPos` positions) that makes the *visible* frame equal `target`.
///
/// Windows 10/11 windows have invisible resize borders: `GetWindowRect` is larger than the
/// DWM extended frame bounds by a few pixels on the left, right and bottom. `window` is the
/// current `GetWindowRect`, `visible` the current `DWMWA_EXTENDED_FRAME_BOUNDS`; their
/// difference is applied around `target` so adjacent tiles touch without gaps or overlap.
pub fn outer_rect_for_visible(target: Rect, window: PixelRect, visible: PixelRect) -> PixelRect {
    let inset_left = visible.left - window.left;
    let inset_top = visible.top - window.top;
    let inset_right = window.right - visible.right;
    let inset_bottom = window.bottom - visible.bottom;
    let left = target.x.round() as i32;
    let top = target.y.round() as i32;
    let right = (target.x + target.width).round() as i32;
    let bottom = (target.y + target.height).round() as i32;
    PixelRect::new(
        left - inset_left,
        top - inset_top,
        right + inset_right,
        bottom + inset_bottom,
    )
}

/// Whether `visible` already equals `target` once rounded to whole pixels.
pub fn frame_matches(target: Rect, visible: PixelRect) -> bool {
    let want = PixelRect::new(
        target.x.round() as i32,
        target.y.round() as i32,
        (target.x + target.width).round() as i32,
        (target.y + target.height).round() as i32,
    );
    want == visible
}

/// Whether a window of `window` bounds with no caption fills `monitor` entirely, i.e. is a
/// borderless-fullscreen game/video window that a tiler must leave alone.
pub fn is_fullscreen_cover(window: PixelRect, monitor: PixelRect, has_caption: bool) -> bool {
    !has_caption
        && window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

/// Last path component of a Windows (or POSIX) path: `C:\x\Code.exe` -> `Code.exe`.
pub fn exe_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Shell/system window classes that are never application windows.
const SHELL_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "XamlExplorerHostIslandWindow",
    "Windows.UI.Core.CoreWindow",
    "ForegroundStaging",
    "MultitaskingViewFrame",
    "Shell_InputSwitchTopLevelWindow",
    "EdgeUiInputTopWndClass",
];

/// Shell-host executables whose windows are overlays (Start, Search, Action Center...).
const SHELL_EXES: &[&str] = &[
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "searchapp.exe",
    "searchui.exe",
    "shellexperiencehost.exe",
    "lockapp.exe",
    "textinputhost.exe",
];

/// Everything the managed-window predicate needs about one top-level window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowFlags {
    pub visible: bool,
    pub cloaked: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub tool_window: bool,
    pub app_window: bool,
    pub no_activate: bool,
    pub has_caption: bool,
    pub has_thick_frame: bool,
    pub has_owner: bool,
    pub own_process: bool,
    pub fullscreen_cover: bool,
    pub class_name: String,
    pub exe: String,
    pub title: String,
}

fn is_shell(f: &WindowFlags) -> bool {
    SHELL_CLASSES.contains(&f.class_name.as_str())
        || SHELL_EXES.contains(&f.exe.to_ascii_lowercase().as_str())
}

/// Shown by `windows.list`: real, visible, titled application windows (minimized included).
pub fn is_listed(f: &WindowFlags) -> bool {
    f.visible
        && !f.cloaked
        && !f.title.is_empty()
        && !f.own_process
        && !is_shell(f)
        && (!f.tool_window || f.app_window)
}

/// Tileable by a window manager: listed, not minimized, not a borderless fullscreen cover,
/// not an owned popup/dialog, not non-activating, and with normal app-window frame traits.
/// Maximized windows are managed (the backend restores them before moving).
pub fn is_managed(f: &WindowFlags) -> bool {
    is_listed(f)
        && !f.minimized
        && !f.fullscreen_cover
        && !f.no_activate
        && !f.tool_window
        && (!f.has_owner || f.app_window)
        && (f.has_caption || f.has_thick_frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal() -> WindowFlags {
        WindowFlags {
            visible: true,
            has_caption: true,
            has_thick_frame: true,
            class_name: "Notepad".into(),
            exe: "notepad.exe".into(),
            title: "Untitled".into(),
            ..WindowFlags::default()
        }
    }

    #[test]
    fn vk_codes() {
        assert_eq!(vk_for_key("a"), Some(0x41));
        assert_eq!(vk_for_key("z"), Some(0x5A));
        assert_eq!(vk_for_key("0"), Some(0x30));
        assert_eq!(vk_for_key("9"), Some(0x39));
        assert_eq!(vk_for_key("f1"), Some(0x70));
        assert_eq!(vk_for_key("f12"), Some(0x7B));
        assert_eq!(vk_for_key("f24"), Some(0x87));
        assert_eq!(vk_for_key("f25"), None);
        assert_eq!(vk_for_key("left"), Some(0x25));
        assert_eq!(vk_for_key("return"), Some(0x0D));
        assert_eq!(vk_for_key("comma"), Some(0xBC));
        assert_eq!(vk_for_key("grave"), Some(0xC0));
        assert_eq!(vk_for_key("nope"), None);
    }

    #[test]
    fn every_chord_key_has_a_vk() {
        let mut keys: Vec<String> = ('a'..='z').map(String::from).collect();
        keys.extend(('0'..='9').map(String::from));
        keys.extend((1..=24).map(|n| format!("f{n}")));
        for k in [
            "left",
            "right",
            "up",
            "down",
            "space",
            "return",
            "tab",
            "escape",
            "backspace",
            "comma",
            "period",
            "minus",
            "equal",
            "slash",
            "backslash",
            "semicolon",
            "quote",
            "grave",
            "lbracket",
            "rbracket",
        ] {
            keys.push(k.to_string());
        }
        let mut seen = std::collections::HashSet::new();
        for k in &keys {
            let vk = vk_for_key(k).unwrap_or_else(|| panic!("no vk for {k}"));
            assert!(seen.insert(vk), "duplicate vk for {k}");
        }
    }

    #[test]
    fn modifiers() {
        assert_eq!(modifier_flags(false, false, false, false), MOD_NOREPEAT);
        assert_eq!(
            modifier_flags(true, true, true, true),
            MOD_NOREPEAT | MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_WIN
        );
        assert_eq!(
            modifier_flags(false, true, true, false),
            MOD_NOREPEAT | MOD_ALT | MOD_SHIFT
        );
    }

    #[test]
    fn outer_rect_adds_invisible_borders() {
        // Typical Win10/11: 7px invisible border left/right/bottom, none on top.
        let window = PixelRect::new(93, 100, 1007, 807);
        let visible = PixelRect::new(100, 100, 1000, 800);
        let out = outer_rect_for_visible(Rect::new(0.0, 0.0, 960.0, 540.0), window, visible);
        assert_eq!(out, PixelRect::new(-7, 0, 967, 547));
        // Applying it to a window with those insets yields the target as visible frame.
        assert_eq!(out.width() - 14, 960);
    }

    #[test]
    fn outer_rect_without_borders_is_identity_and_rounds() {
        let r = PixelRect::new(10, 10, 110, 110);
        let out = outer_rect_for_visible(Rect::new(0.4, 0.6, 99.5, 50.2), r, r);
        assert_eq!(out, PixelRect::new(0, 1, 100, 51));
    }

    #[test]
    fn adjacent_tiles_have_no_gap() {
        let window = PixelRect::new(0, 0, 114, 107);
        let visible = PixelRect::new(7, 0, 107, 100);
        let a = outer_rect_for_visible(Rect::new(0.0, 0.0, 500.0, 500.0), window, visible);
        let b = outer_rect_for_visible(Rect::new(500.0, 0.0, 500.0, 500.0), window, visible);
        // Visible edges: a.right - 7 == 500 == b.left + 7.
        assert_eq!(a.right - 7, 500);
        assert_eq!(b.left + 7, 500);
    }

    #[test]
    fn frame_matching() {
        assert!(frame_matches(
            Rect::new(10.2, 20.0, 100.0, 50.0),
            PixelRect::new(10, 20, 110, 70)
        ));
        assert!(!frame_matches(
            Rect::new(10.0, 20.0, 100.0, 50.0),
            PixelRect::new(10, 20, 111, 70)
        ));
    }

    #[test]
    fn rect_conversion() {
        let r = rect_from_pixels(PixelRect::new(-1920, 10, 0, 1090));
        assert_eq!(r, Rect::new(-1920.0, 10.0, 1920.0, 1080.0));
        let degenerate = rect_from_pixels(PixelRect::new(5, 5, 1, 1));
        assert_eq!((degenerate.width, degenerate.height), (0.0, 0.0));
    }

    #[test]
    fn fullscreen_detection() {
        let mon = PixelRect::new(0, 0, 1920, 1080);
        assert!(is_fullscreen_cover(mon, mon, false));
        assert!(!is_fullscreen_cover(mon, mon, true));
        assert!(!is_fullscreen_cover(
            PixelRect::new(0, 0, 1920, 1040),
            mon,
            false
        ));
    }

    #[test]
    fn exe_names() {
        assert_eq!(exe_name(r"C:\Program Files\Code\Code.exe"), "Code.exe");
        assert_eq!(exe_name("a/b/c.exe"), "c.exe");
        assert_eq!(exe_name("plain.exe"), "plain.exe");
        assert_eq!(exe_name(""), "");
    }

    #[test]
    fn normal_window_is_managed() {
        assert!(is_managed(&normal()));
        assert!(is_listed(&normal()));
    }

    #[test]
    fn rejects_invisible_cloaked_minimized_untitled() {
        let mut f = normal();
        f.visible = false;
        assert!(!is_managed(&f) && !is_listed(&f));
        let mut f = normal();
        f.cloaked = true;
        assert!(!is_managed(&f) && !is_listed(&f));
        let mut f = normal();
        f.title.clear();
        assert!(!is_managed(&f) && !is_listed(&f));
        let mut f = normal();
        f.minimized = true;
        assert!(!is_managed(&f));
        assert!(is_listed(&f));
    }

    #[test]
    fn rejects_tool_owned_noactivate_fullscreen() {
        let mut f = normal();
        f.tool_window = true;
        assert!(!is_managed(&f) && !is_listed(&f));
        f.app_window = true; // WS_EX_APPWINDOW overrides tool style for listing
        assert!(is_listed(&f));
        assert!(!is_managed(&f));
        let mut f = normal();
        f.has_owner = true;
        assert!(!is_managed(&f));
        f.app_window = true;
        assert!(is_managed(&f));
        let mut f = normal();
        f.no_activate = true;
        assert!(!is_managed(&f));
        let mut f = normal();
        f.fullscreen_cover = true;
        assert!(!is_managed(&f));
    }

    #[test]
    fn maximized_is_managed_and_frameless_is_not() {
        let mut f = normal();
        f.maximized = true;
        assert!(is_managed(&f));
        let mut f = normal();
        f.has_caption = false;
        f.has_thick_frame = false;
        assert!(!is_managed(&f));
        f.has_thick_frame = true; // custom-drawn but resizable app
        assert!(is_managed(&f));
    }

    #[test]
    fn rejects_shell_windows_and_own_process() {
        for class in [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Windows.UI.Core.CoreWindow",
        ] {
            let mut f = normal();
            f.class_name = class.into();
            assert!(!is_managed(&f), "{class}");
        }
        for exe in ["SearchHost.exe", "StartMenuExperienceHost.exe"] {
            let mut f = normal();
            f.exe = exe.into();
            assert!(!is_managed(&f), "{exe}");
        }
        let mut f = normal();
        f.own_process = true;
        assert!(!is_managed(&f));
    }
}
