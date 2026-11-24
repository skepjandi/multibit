//! Pure EWMH/ICCCM decoding and geometry math for the X11 backend. Takes already-fetched
//! property values, so none of it needs an X server.

use crate::Rect;

/// Atom ids of the EWMH names the filters compare against (interned by the X11 backend).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WmAtoms {
    pub type_normal: u32,
    pub type_dialog: u32,
    pub state_hidden: u32,
    pub state_fullscreen: u32,
    pub state_skip_taskbar: u32,
    pub state_max_horz: u32,
    pub state_max_vert: u32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct WmState {
    pub hidden: bool,
    pub fullscreen: bool,
    pub skip_taskbar: bool,
    pub max_horz: bool,
    pub max_vert: bool,
}

impl WmState {
    pub fn decode(state: &[u32], atoms: &WmAtoms) -> Self {
        let has = |atom: u32| state.contains(&atom);
        Self {
            hidden: has(atoms.state_hidden),
            fullscreen: has(atoms.state_fullscreen),
            skip_taskbar: has(atoms.state_skip_taskbar),
            max_horz: has(atoms.state_max_horz),
            max_vert: has(atoms.state_max_vert),
        }
    }

    pub fn maximized(&self) -> bool {
        self.max_horz || self.max_vert
    }
}

/// Normal and dialog windows are tileable; no `_NET_WM_WINDOW_TYPE` means normal (EWMH).
/// Docks, desktops, menus, tooltips, splash screens etc. are excluded.
pub(super) fn is_normal_or_dialog(types: &[u32], atoms: &WmAtoms) -> bool {
    types.is_empty()
        || types
            .iter()
            .any(|t| *t == atoms.type_normal || *t == atoms.type_dialog)
}

pub(super) const STICKY_DESKTOP: u32 = 0xFFFF_FFFF;

/// Whether a window is on the desktop the user is looking at. Unknown values count as yes.
pub(super) fn on_desktop(window: Option<u32>, current: Option<u32>) -> bool {
    match (window, current) {
        (Some(STICKY_DESKTOP), _) => true,
        (Some(w), Some(c)) => w == c,
        _ => true,
    }
}

/// `_NET_FRAME_EXTENTS`: window-manager decoration around the client window.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct FrameExtents {
    pub left: u32,
    pub right: u32,
    pub top: u32,
    pub bottom: u32,
}

impl FrameExtents {
    pub fn from_property(values: &[u32]) -> Option<Self> {
        match values {
            [left, right, top, bottom, ..] => Some(Self {
                left: *left,
                right: *right,
                top: *top,
                bottom: *bottom,
            }),
            _ => None,
        }
    }
}

/// Client-area rectangle (what X reports) -> outer frame including decorations.
pub(super) fn client_to_outer(client: Rect, e: FrameExtents) -> Rect {
    Rect::new(
        client.x - f64::from(e.left),
        client.y - f64::from(e.top),
        client.width + f64::from(e.left + e.right),
        client.height + f64::from(e.top + e.bottom),
    )
}

/// Outer frame -> client-area rectangle to request from the window manager (min 1x1).
pub(super) fn outer_to_client(outer: Rect, e: FrameExtents) -> Rect {
    Rect::new(
        outer.x + f64::from(e.left),
        outer.y + f64::from(e.top),
        (outer.width - f64::from(e.left + e.right)).max(1.0),
        (outer.height - f64::from(e.top + e.bottom)).max(1.0),
    )
}

/// `WM_CLASS` is two NUL-terminated strings: instance then class. Returns `(instance, class)`.
pub(super) fn parse_wm_class(bytes: &[u8]) -> (String, String) {
    let mut parts = bytes
        .split(|b| *b == 0)
        .map(|p| String::from_utf8_lossy(p).into_owned());
    let instance = parts.next().unwrap_or_default();
    let class = parts.next().unwrap_or_default();
    (instance, class)
}

/// Text properties (`_NET_WM_NAME` UTF-8; `WM_NAME` Latin-1/compound, decoded leniently).
pub(super) fn decode_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches('\0')
        .to_string()
}

/// Application name for a window: class, else instance.
pub(super) fn app_name(wm_class: &[u8]) -> String {
    let (instance, class) = parse_wm_class(wm_class);
    if class.is_empty() {
        instance
    } else {
        class
    }
}

// --- client messages -------------------------------------------------------------------

const SOURCE_PAGER: u32 = 2;
const NORTH_WEST_GRAVITY: u32 = 1;

/// `_NET_MOVERESIZE_WINDOW` data. With NorthWest gravity x/y are the top-left of the window
/// *frame* (decorations included) and w/h the client size, independent of the window's own
/// gravity hint. StaticGravity (x/y = client top-left) left openbox one pixel off per request;
/// NorthWest is exact on openbox, icewm, fluxbox, metacity and jwm.
pub(super) fn moveresize_data(outer: Rect, client: Rect) -> [u32; 5] {
    let flags = NORTH_WEST_GRAVITY | (0xF << 8) | (SOURCE_PAGER << 12);
    [
        flags,
        (outer.x.round() as i32) as u32,
        (outer.y.round() as i32) as u32,
        client.width.round().max(1.0) as u32,
        client.height.round().max(1.0) as u32,
    ]
}

pub(super) const STATE_REMOVE: u32 = 0;

/// `_NET_WM_STATE` request data.
pub(super) fn wm_state_data(action: u32, first: u32, second: u32) -> [u32; 5] {
    [action, first, second, SOURCE_PAGER, 0]
}

/// `_NET_ACTIVE_WINDOW` request data: source pager, current time, no requestor window.
pub(super) fn active_window_data() -> [u32; 5] {
    [SOURCE_PAGER, 0, 0, 0, 0]
}

// --- work area -------------------------------------------------------------------------

/// A panel's reserved screen edge from `_NET_WM_STRUT_PARTIAL` / `_NET_WM_STRUT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Strut {
    pub left: u32,
    pub right: u32,
    pub top: u32,
    pub bottom: u32,
    pub left_range: (u32, u32),
    pub right_range: (u32, u32),
    pub top_range: (u32, u32),
    pub bottom_range: (u32, u32),
}

impl Strut {
    /// 12 values (partial) or 4 values (applies along the whole edge); anything else, or an
    /// all-zero strut, is ignored.
    pub fn from_property(values: &[u32]) -> Option<Self> {
        let full = (0, u32::MAX);
        let strut = match values {
            [l, r, t, b, ls, le, rs, re, ts, te, bs, be, ..] => Self {
                left: *l,
                right: *r,
                top: *t,
                bottom: *b,
                left_range: (*ls, *le),
                right_range: (*rs, *re),
                top_range: (*ts, *te),
                bottom_range: (*bs, *be),
            },
            [l, r, t, b] => Self {
                left: *l,
                right: *r,
                top: *t,
                bottom: *b,
                left_range: full,
                right_range: full,
                top_range: full,
                bottom_range: full,
            },
            _ => return None,
        };
        (strut.left | strut.right | strut.top | strut.bottom != 0).then_some(strut)
    }
}

fn overlaps(range: (u32, u32), start: f64, end: f64) -> bool {
    f64::from(range.0) < end && f64::from(range.1) >= start
}

/// Monitor rectangle minus the panel struts that reach into it. Struts are measured from the
/// edges of the whole screen (root window), not of the monitor.
pub(super) fn work_area(
    monitor: Rect,
    screen_width: f64,
    screen_height: f64,
    struts: &[Strut],
) -> Rect {
    let (mut left, mut right, mut top, mut bottom) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for s in struts {
        if s.left > 0 && overlaps(s.left_range, monitor.y, monitor.bottom()) {
            left = left.max(f64::from(s.left) - monitor.x);
        }
        if s.right > 0 && overlaps(s.right_range, monitor.y, monitor.bottom()) {
            right = right.max(monitor.right() - (screen_width - f64::from(s.right)));
        }
        if s.top > 0 && overlaps(s.top_range, monitor.x, monitor.right()) {
            top = top.max(f64::from(s.top) - monitor.y);
        }
        if s.bottom > 0 && overlaps(s.bottom_range, monitor.x, monitor.right()) {
            bottom = bottom.max(monitor.bottom() - (screen_height - f64::from(s.bottom)));
        }
    }
    let (left, right, top, bottom) = (
        left.clamp(0.0, monitor.width),
        right.clamp(0.0, monitor.width),
        top.clamp(0.0, monitor.height),
        bottom.clamp(0.0, monitor.height),
    );
    Rect::new(
        monitor.x + left,
        monitor.y + top,
        (monitor.width - left - right).max(0.0),
        (monitor.height - top - bottom).max(0.0),
    )
}

/// `_NET_WORKAREA` entry (x, y, w, h) for a desktop; falls back to desktop 0.
pub(super) fn pick_workarea(values: &[u32], desktop: u32) -> Option<Rect> {
    let entry = |index: usize| {
        values.get(index * 4..index * 4 + 4).map(|v| {
            Rect::new(
                f64::from(v[0] as i32),
                f64::from(v[1] as i32),
                f64::from(v[2]),
                f64::from(v[3]),
            )
        })
    };
    entry(desktop as usize).or_else(|| entry(0))
}

/// Intersection of two rectangles; empty (zero size) when they do not overlap.
pub(super) fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = a.right().min(b.right());
    let bottom = a.bottom().min(b.bottom());
    Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATOMS: WmAtoms = WmAtoms {
        type_normal: 10,
        type_dialog: 11,
        state_hidden: 20,
        state_fullscreen: 21,
        state_skip_taskbar: 22,
        state_max_horz: 23,
        state_max_vert: 24,
    };

    #[test]
    fn window_type_filter() {
        assert!(is_normal_or_dialog(&[], &ATOMS));
        assert!(is_normal_or_dialog(&[10], &ATOMS));
        assert!(is_normal_or_dialog(&[11, 99], &ATOMS));
        assert!(!is_normal_or_dialog(&[99], &ATOMS)); // dock/menu/tooltip/...
    }

    #[test]
    fn state_decoding() {
        let s = WmState::decode(&[20, 23, 99], &ATOMS);
        assert!(s.hidden && s.max_horz && s.maximized());
        assert!(!s.fullscreen && !s.skip_taskbar && !s.max_vert);
        assert_eq!(WmState::decode(&[], &ATOMS), WmState::default());
    }

    #[test]
    fn desktop_membership() {
        assert!(on_desktop(Some(STICKY_DESKTOP), Some(2)));
        assert!(on_desktop(Some(2), Some(2)));
        assert!(!on_desktop(Some(1), Some(2)));
        assert!(on_desktop(None, Some(2)));
        assert!(on_desktop(Some(1), None));
    }

    #[test]
    fn frame_extents_roundtrip() {
        let e = FrameExtents::from_property(&[1, 2, 28, 3]).unwrap();
        assert_eq!(FrameExtents::from_property(&[1, 2]), None);
        let client = Rect::new(101.0, 128.0, 500.0, 300.0);
        let outer = client_to_outer(client, e);
        assert_eq!(outer, Rect::new(100.0, 100.0, 503.0, 331.0));
        assert_eq!(outer_to_client(outer, e), client);
        let tiny = outer_to_client(Rect::new(0.0, 0.0, 2.0, 5.0), e);
        assert_eq!((tiny.width, tiny.height), (1.0, 1.0));
    }

    #[test]
    fn class_and_text_decoding() {
        assert_eq!(
            parse_wm_class(b"navigator\0Firefox\0"),
            ("navigator".to_string(), "Firefox".to_string())
        );
        assert_eq!(app_name(b"navigator\0Firefox\0"), "Firefox");
        assert_eq!(app_name(b"only\0"), "only");
        assert_eq!(app_name(b""), "");
        assert_eq!(decode_text("héllo\0".as_bytes()), "héllo");
    }

    #[test]
    fn moveresize_message() {
        let d = moveresize_data(
            Rect::new(-10.0, 20.0, 642.0, 503.0),
            Rect::new(-9.0, 42.0, 640.0, 480.0),
        );
        assert_eq!(d[0], 1 | 0xF00 | (2 << 12));
        assert_eq!(d[1] as i32, -10);
        assert_eq!(&d[2..], &[20, 640, 480]);
        assert_eq!(wm_state_data(STATE_REMOVE, 23, 24), [0, 23, 24, 2, 0]);
        assert_eq!(active_window_data(), [2, 0, 0, 0, 0]);
    }

    #[test]
    fn strut_parsing() {
        assert_eq!(Strut::from_property(&[0, 0, 0, 0]), None);
        assert_eq!(Strut::from_property(&[1, 2]), None);
        let s = Strut::from_property(&[0, 0, 30, 0]).unwrap();
        assert_eq!(s.top, 30);
        assert_eq!(s.top_range, (0, u32::MAX));
        let p = Strut::from_property(&[0, 0, 30, 0, 0, 0, 0, 0, 0, 1919, 0, 0]).unwrap();
        assert_eq!(p.top_range, (0, 1919));
    }

    #[test]
    fn work_area_single_monitor_with_top_and_bottom_panels() {
        let monitor = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let top = Strut::from_property(&[0, 0, 30, 0]).unwrap();
        let bottom = Strut::from_property(&[0, 0, 0, 40]).unwrap();
        let area = work_area(monitor, 1920.0, 1080.0, &[top, bottom]);
        assert_eq!(area, Rect::new(0.0, 30.0, 1920.0, 1010.0));
    }

    #[test]
    fn work_area_panel_on_first_of_two_monitors_only_affects_it() {
        let screen = (3840.0, 1080.0);
        // 30px top panel spanning only the left monitor (x 0..1919)
        let panel = Strut::from_property(&[0, 0, 30, 0, 0, 0, 0, 0, 0, 1919, 0, 0]).unwrap();
        let left = work_area(
            Rect::new(0.0, 0.0, 1920.0, 1080.0),
            screen.0,
            screen.1,
            &[panel],
        );
        let right = work_area(
            Rect::new(1920.0, 0.0, 1920.0, 1080.0),
            screen.0,
            screen.1,
            &[panel],
        );
        assert_eq!(left, Rect::new(0.0, 30.0, 1920.0, 1050.0));
        assert_eq!(right, Rect::new(1920.0, 0.0, 1920.0, 1080.0));
    }

    #[test]
    fn work_area_edge_struts_are_screen_relative() {
        let screen = (3840.0, 1080.0);
        let left_dock = Strut::from_property(&[50, 0, 0, 0]).unwrap();
        let right_dock = Strut::from_property(&[0, 60, 0, 0]).unwrap();
        let m1 = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let m2 = Rect::new(1920.0, 0.0, 1920.0, 1080.0);
        let a1 = work_area(m1, screen.0, screen.1, &[left_dock, right_dock]);
        let a2 = work_area(m2, screen.0, screen.1, &[left_dock, right_dock]);
        assert_eq!(a1, Rect::new(50.0, 0.0, 1870.0, 1080.0));
        assert_eq!(a2, Rect::new(1920.0, 0.0, 1860.0, 1080.0));
    }

    #[test]
    fn workarea_property_and_intersection() {
        let values = [0, 30, 1920, 1050, 0, 0, 1920, 1080];
        assert_eq!(
            pick_workarea(&values, 0),
            Some(Rect::new(0.0, 30.0, 1920.0, 1050.0))
        );
        assert_eq!(
            pick_workarea(&values, 1),
            Some(Rect::new(0.0, 0.0, 1920.0, 1080.0))
        );
        // out-of-range desktop falls back to desktop 0
        assert_eq!(pick_workarea(&values, 7), pick_workarea(&values, 0));
        assert_eq!(pick_workarea(&[], 0), None);
        let i = intersect(
            Rect::new(0.0, 0.0, 100.0, 100.0),
            Rect::new(50.0, 50.0, 100.0, 100.0),
        );
        assert_eq!(i, Rect::new(50.0, 50.0, 50.0, 50.0));
        let none = intersect(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rect::new(50.0, 50.0, 10.0, 10.0),
        );
        assert_eq!((none.width, none.height), (0.0, 0.0));
    }
}
