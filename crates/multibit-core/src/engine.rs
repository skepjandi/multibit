//! Applies the pure tiling state to the real desktop through a [`WindowBackend`].

use multibit_config::{Config as Settings, FloatRule, TilingSettings};
use multibit_layout::{Layout, Params, Rect};
use multibit_platform::{DisplayInfo, PlatformError, WindowBackend, WindowId, WindowInfo};
use multibit_tiling::{
    Config as TilerConfig, Direction, DisplayId, DisplayMove, DisplaySpec, Present, Status, Tiler,
    TilingError,
};
use serde::Serialize;
use std::collections::HashMap;

/// A window within this many points of its target is left alone.
const MOVE_TOLERANCE: f64 = 2.0;
/// How far a window manager may pull a parked window back onto the display (macOS keeps ~50 px
/// of the title bar reachable, openbox ~60 px in each direction).
const PARK_CLAMP: f64 = 120.0;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("tiling is disabled; enable it first")]
    Disabled,
    #[error(transparent)]
    Tiling(#[from] TilingError),
    #[error(transparent)]
    Platform(#[from] PlatformError),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Serialize)]
pub struct EngineStatus {
    pub enabled: bool,
    pub last_error: Option<String>,
    #[serde(flatten)]
    pub tiling: Status,
}

/// What a command wants done to the real desktop after the tiler state changed.
#[derive(Default)]
struct Effect {
    focus: Option<WindowId>,
    moved: Option<DisplayMove>,
}

impl From<Option<WindowId>> for Effect {
    fn from(focus: Option<WindowId>) -> Self {
        Effect { focus, moved: None }
    }
}

pub struct TilingEngine {
    tiler: Tiler,
    tiler_config: TilerConfig,
    rules: Vec<FloatRule>,
    enabled: bool,
    /// Each window's frame the first time tiling saw it, restored when tiling is disabled.
    originals: HashMap<WindowId, Rect>,
    last_error: Option<String>,
    /// Display areas and window frames as of the last refresh.
    areas: HashMap<DisplayId, Rect>,
    frames: HashMap<WindowId, Rect>,
}

fn tiler_config(settings: &TilingSettings) -> TilerConfig {
    TilerConfig {
        workspaces: settings.workspaces,
        layout: settings.layout,
        params: Params {
            gap: settings.gap,
            outer_gap: settings.outer_gap,
            main_ratio: settings.main_ratio,
        },
    }
}

/// Where a hidden window goes: a corner of its home display that no other display covers.
/// Bottom-right is preferred; bottom-left is used when a neighbor sits to the right.
fn park_rect(current: &Rect, home: &Rect, all: &[Rect]) -> Rect {
    let size = (current.width, current.height);
    let bottom_right = Rect::new(home.right() - 1.0, home.bottom() - 1.0, size.0, size.1);
    let bottom_left = Rect::new(home.x - size.0 + 1.0, home.bottom() - 1.0, size.0, size.1);
    let clear = |r: &Rect| all.iter().filter(|a| *a != home).all(|a| !a.intersects(r));
    [bottom_right, bottom_left]
        .into_iter()
        .find(clear)
        .unwrap_or(bottom_right)
}

/// A window sitting in either parking spot of `area`.
///
/// Window managers pull a window sent off-screen partly back, so a window within `PARK_CLAMP`
/// of the parking corner counts as parked.
fn is_parked_on(frame: &Rect, area: &Rect) -> bool {
    let below = frame.y >= area.bottom() - PARK_CLAMP;
    below && (frame.x >= area.right() - PARK_CLAMP || frame.right() <= area.x + PARK_CLAMP)
}

/// The display a window is parked on, if it is parked at all. A window whose origin lies on
/// another display (a normally placed window on a diagonal neighbor) is not parked.
fn parked_display(frame: &Rect, displays: &[DisplayInfo]) -> Option<DisplayId> {
    let origin = (frame.x + 0.5, frame.y + 0.5);
    displays
        .iter()
        .filter(|d| is_parked_on(frame, &d.area))
        .find(|d| {
            !displays
                .iter()
                .any(|o| o.id != d.id && o.area.contains_point(origin.0, origin.1))
        })
        .map(|d| d.id)
}

fn distance_to(area: &Rect, (x, y): (f64, f64)) -> f64 {
    let dx = (area.x - x).max(0.0).max(x - area.right());
    let dy = (area.y - y).max(0.0).max(y - area.bottom());
    dx.hypot(dy)
}

/// The display a window belongs to and whether it is parked. `None` without displays.
fn locate(frame: &Rect, displays: &[DisplayInfo]) -> Option<(DisplayId, bool)> {
    if let Some(id) = parked_display(frame, displays) {
        return Some((id, true));
    }
    let center = frame.center();
    displays
        .iter()
        .min_by(|a, b| distance_to(&a.area, center).total_cmp(&distance_to(&b.area, center)))
        .map(|d| (d.id, false))
}

fn matches_rules(rules: &[FloatRule], window: &WindowInfo) -> bool {
    let lower = |s: &str| s.to_lowercase();
    rules.iter().any(|rule| {
        rule.app
            .as_ref()
            .map_or(true, |app| lower(app) == lower(&window.app))
            && rule
                .title_contains
                .as_ref()
                .map_or(true, |t| lower(&window.title).contains(&lower(t)))
    })
}

/// `frame` re-expressed on `to` at the same relative position, kept inside it.
fn translate(frame: &Rect, from: &Rect, to: &Rect) -> Rect {
    let width = frame.width.min(to.width);
    let height = frame.height.min(to.height);
    let rx = (frame.x - from.x) / from.width.max(1.0);
    let ry = (frame.y - from.y) / from.height.max(1.0);
    let x = (to.x + rx * to.width).clamp(to.x, (to.right() - width).max(to.x));
    let y = (to.y + ry * to.height).clamp(to.y, (to.bottom() - height).max(to.y));
    Rect::new(x, y, width, height)
}

fn centered(frame: &Rect, area: &Rect) -> Rect {
    let (w, h) = (frame.width.min(area.width), frame.height.min(area.height));
    let (cx, cy) = area.center();
    Rect::new(cx - w / 2.0, cy - h / 2.0, w, h)
}

impl TilingEngine {
    pub fn new(settings: &Settings) -> Self {
        let config = tiler_config(&settings.tiling);
        Self {
            tiler: Tiler::new(config),
            tiler_config: config,
            rules: settings.float_rules.clone(),
            enabled: false,
            originals: HashMap::new(),
            last_error: None,
            areas: HashMap::new(),
            frames: HashMap::new(),
        }
    }

    pub fn status(&self) -> EngineStatus {
        EngineStatus {
            enabled: self.enabled,
            last_error: self.last_error.clone(),
            tiling: self.tiler.status(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Apply new settings live: layout parameters, workspace count and float rules.
    pub fn apply_config(
        &mut self,
        backend: &dyn WindowBackend,
        settings: &Settings,
    ) -> Result<(), EngineError> {
        self.tiler_config = tiler_config(&settings.tiling);
        self.rules = settings.float_rules.clone();
        self.tiler.set_config(self.tiler_config);
        if !self.enabled {
            return Ok(());
        }
        let wanted: Vec<(WindowId, bool)> = backend
            .managed_windows()?
            .iter()
            .map(|w| (w.id, matches_rules(&self.rules, w)))
            .collect();
        self.tiler.set_rule_floats(&wanted);
        self.refresh(backend, false)
    }

    pub fn set_enabled(
        &mut self,
        backend: &dyn WindowBackend,
        enabled: bool,
    ) -> Result<(), EngineError> {
        if enabled == self.enabled {
            return Ok(());
        }
        if enabled {
            // Fail now (e.g. missing permission) rather than silently ticking forever.
            backend.managed_windows()?;
            self.enabled = true;
            self.last_error = None;
            if let Err(e) = self.refresh(backend, true) {
                // Never report an error while staying enabled (e.g. every display asleep).
                let _ = self.release_all(backend);
                let _ = backend.release();
                self.reset();
                return Err(e);
            }
            Ok(())
        } else {
            // Leave the enabled state first: if the desktop cannot be read (no display, lost
            // permission) disabling must still work, and the error only says restore failed.
            let released = self.release_all(backend);
            let handed_back = backend.release().map_err(EngineError::from);
            self.reset();
            released.and(handed_back)
        }
    }

    fn reset(&mut self) {
        self.enabled = false;
        self.originals.clear();
        self.last_error = None;
        self.tiler = Tiler::new(self.tiler_config);
    }

    /// Reconcile with the desktop (event-driven and as a slow safety net). Errors are
    /// remembered in `status` instead of being returned, so a transient failure does not stop
    /// the loop.
    pub fn tick(&mut self, backend: &dyn WindowBackend) {
        if !self.enabled {
            return;
        }
        self.last_error = self.refresh(backend, true).err().map(|e| e.to_string());
    }

    /// Read the desktop, update state, move windows to their targets.
    fn refresh(
        &mut self,
        backend: &dyn WindowBackend,
        follow_focus: bool,
    ) -> Result<(), EngineError> {
        let displays = backend.displays()?;
        if displays.is_empty() {
            return Err(PlatformError::Backend("the OS reported no displays".into()).into());
        }
        let specs: Vec<DisplaySpec> = displays
            .iter()
            .map(|d| DisplaySpec {
                id: d.id,
                primary: d.primary,
                area: d.area,
            })
            .collect();
        self.tiler.set_displays(&specs);
        self.areas = displays.iter().map(|d| (d.id, d.area)).collect();
        let all_areas: Vec<Rect> = displays.iter().map(|d| d.area).collect();

        let windows = backend.managed_windows()?;
        let mut present = Vec::with_capacity(windows.len());
        let mut parked: HashMap<WindowId, DisplayId> = HashMap::new();
        for w in &windows {
            let Some((display, is_parked)) = locate(&w.frame, &displays) else {
                continue;
            };
            if is_parked {
                parked.insert(w.id, display);
            }
            present.push(Present {
                id: w.id,
                display,
                parked: is_parked,
                float_rule: matches_rules(&self.rules, w),
            });
        }
        let unreachable = backend.unreachable_windows().unwrap_or_default();
        self.tiler.sync_with(&present, &unreachable);
        self.frames = windows.iter().map(|w| (w.id, w.frame)).collect();
        self.originals
            .retain(|id, _| self.frames.contains_key(id) || unreachable.contains(id));
        for w in &windows {
            // A window already parked has no meaningful original (left by a crashed run).
            if !parked.contains_key(&w.id) {
                self.originals.entry(w.id).or_insert(w.frame);
            }
        }
        if follow_focus {
            if let Some(focused) = backend.focused_window()? {
                // A focused window parked off-screen (hidden workspace) must not pull us back.
                if self.frames.contains_key(&focused) && !parked.contains_key(&focused) {
                    self.tiler.note_focus(focused);
                }
            }
        }

        let mut moves: Vec<(WindowId, Rect)> = Vec::new();
        for (id, target) in self.tiler.placements() {
            if self
                .frames
                .get(&id)
                .is_some_and(|cur| !cur.approx_eq(&target, MOVE_TOLERANCE))
            {
                moves.push((id, target));
            }
        }
        for (id, home) in self.tiler.hidden() {
            let (Some(cur), Some(area)) = (self.frames.get(&id), self.areas.get(&home)) else {
                continue;
            };
            if !is_parked_on(cur, area) {
                moves.push((id, park_rect(cur, area, &all_areas)));
            }
        }
        // Floating windows are never parked; pull back any that are (e.g. a rule or the user
        // floated a window that sat on a hidden workspace).
        for w in &windows {
            if let (true, Some(display)) = (self.tiler.is_floating(w.id), parked.get(&w.id)) {
                let target = match (self.originals.get(&w.id), self.areas.get(display)) {
                    (Some(original), _) => *original,
                    (None, Some(area)) => centered(&w.frame, area),
                    (None, None) => continue,
                };
                moves.push((w.id, target));
            }
        }
        backend.set_frames(&moves)?;
        Ok(())
    }

    /// Put every window back where it was before tiling started. Windows that were already
    /// parked when first seen have no original; they are centered on their display instead.
    fn release_all(&mut self, backend: &dyn WindowBackend) -> Result<(), EngineError> {
        // No displays (all asleep) still lets recorded originals be restored.
        let displays = backend.displays().unwrap_or_default();
        let mut frames: Vec<(WindowId, Rect)> = Vec::new();
        for window in backend.managed_windows()? {
            match self.originals.get(&window.id) {
                Some(original) => frames.push((window.id, *original)),
                None => {
                    if let Some(display) = parked_display(&window.frame, &displays)
                        .and_then(|id| displays.iter().find(|d| d.id == id))
                    {
                        frames.push((window.id, centered(&window.frame, &display.area)));
                    }
                }
            }
        }
        self.originals.clear();
        backend.set_frames(&frames)?;
        Ok(())
    }

    pub fn shutdown(&mut self, backend: &dyn WindowBackend) {
        if self.enabled {
            let _ = self.release_all(backend);
            let _ = backend.release();
            self.enabled = false;
        }
    }

    fn command(
        &mut self,
        backend: &dyn WindowBackend,
        change: impl FnOnce(&mut Tiler) -> Result<Effect, EngineError>,
    ) -> Result<(), EngineError> {
        if !self.enabled {
            return Err(EngineError::Disabled);
        }
        self.refresh(backend, true)?;
        let effect = change(&mut self.tiler)?;
        if let Some(moved) = effect.moved.filter(|m| m.floating) {
            // Floating windows are not in a workspace: carry the frame over by hand.
            if let (Some(frame), Some(from), Some(to)) = (
                self.frames.get(&moved.window),
                self.areas.get(&moved.from),
                self.areas.get(&moved.to),
            ) {
                backend.set_frames(&[(moved.window, translate(frame, from, to))])?;
            }
        }
        self.refresh(backend, false)?;
        if let Some(id) = effect.focus {
            backend.focus_window(id)?;
        }
        Ok(())
    }

    pub fn focus(
        &mut self,
        backend: &dyn WindowBackend,
        direction: Direction,
    ) -> Result<(), EngineError> {
        self.command(backend, |t| Ok(t.focus_direction(direction).into()))
    }

    pub fn focus_display(
        &mut self,
        backend: &dyn WindowBackend,
        direction: Direction,
    ) -> Result<(), EngineError> {
        self.command(backend, |t| Ok(t.focus_display(direction)?.into()))
    }

    pub fn move_to_display(
        &mut self,
        backend: &dyn WindowBackend,
        direction: Direction,
    ) -> Result<(), EngineError> {
        self.command(backend, |t| {
            let moved = t.move_focused_to_display(direction)?;
            Ok(Effect {
                focus: Some(moved.window),
                moved: Some(moved),
            })
        })
    }

    pub fn swap(
        &mut self,
        backend: &dyn WindowBackend,
        direction: Direction,
    ) -> Result<(), EngineError> {
        self.command(backend, |t| {
            t.swap_direction(direction);
            Ok(t.focused().into())
        })
    }

    pub fn switch_workspace(
        &mut self,
        backend: &dyn WindowBackend,
        workspace: usize,
    ) -> Result<(), EngineError> {
        self.command(backend, |t| Ok(t.switch_workspace(workspace)?.into()))
    }

    pub fn move_to_workspace(
        &mut self,
        backend: &dyn WindowBackend,
        workspace: usize,
    ) -> Result<(), EngineError> {
        self.command(backend, |t| {
            t.move_focused_to(workspace)?;
            Ok(t.focused().into())
        })
    }

    pub fn set_layout(
        &mut self,
        backend: &dyn WindowBackend,
        layout: Layout,
    ) -> Result<(), EngineError> {
        self.command(backend, |t| {
            t.set_layout(layout);
            Ok(Effect::default())
        })
    }

    pub fn cycle_layout(&mut self, backend: &dyn WindowBackend) -> Result<(), EngineError> {
        self.command(backend, |t| {
            t.cycle_layout();
            Ok(Effect::default())
        })
    }

    pub fn toggle_float(&mut self, backend: &dyn WindowBackend) -> Result<(), EngineError> {
        self.command(backend, |t| {
            t.toggle_float()?;
            Ok(t.focused().into())
        })
    }

    pub fn resize(
        &mut self,
        backend: &dyn WindowBackend,
        direction: Direction,
        amount: f64,
    ) -> Result<(), EngineError> {
        if !(amount.is_finite() && amount > 0.0 && amount <= 0.8) {
            return Err(EngineError::Invalid(
                "params.amount must be a number in (0, 0.8]".into(),
            ));
        }
        self.command(backend, |t| {
            t.resize(direction, amount)?;
            Ok(Effect::default())
        })
    }

    pub fn balance(&mut self, backend: &dyn WindowBackend) -> Result<(), EngineError> {
        self.command(backend, |t| {
            t.balance()?;
            Ok(Effect::default())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// In-memory desktop: records every frame the engine sets.
    struct FakeDesktop {
        windows: Mutex<Vec<WindowInfo>>,
        focused: Mutex<Option<WindowId>>,
        displays: Mutex<Vec<DisplayInfo>>,
    }

    const AREA: Rect = Rect::new(0.0, 25.0, 1000.0, 800.0);
    const SECOND: Rect = Rect::new(1000.0, 0.0, 1200.0, 900.0);

    fn with_rule(app: Option<String>, title_contains: Option<String>) -> Settings {
        Settings {
            float_rules: vec![FloatRule {
                app,
                title_contains,
            }],
            ..Settings::default()
        }
    }

    fn display(id: u64, primary: bool, area: Rect) -> DisplayInfo {
        DisplayInfo { id, primary, area }
    }

    fn window(id: WindowId, app: &str, frame: Rect) -> WindowInfo {
        WindowInfo {
            id,
            pid: 1,
            app: app.into(),
            title: String::new(),
            frame,
            on_screen: true,
        }
    }

    impl FakeDesktop {
        fn with(ids: &[WindowId]) -> Self {
            let windows = ids
                .iter()
                .map(|&id| window(id, "app", Rect::new(100.0, 100.0, 300.0, 300.0)))
                .collect();
            Self {
                windows: Mutex::new(windows),
                focused: Mutex::new(ids.first().copied()),
                displays: Mutex::new(vec![display(0, true, AREA)]),
            }
        }

        /// Windows 1,2 on the primary display, 3 on the second.
        fn two_displays() -> Self {
            let desktop = Self::with(&[1, 2]);
            desktop.windows.lock().unwrap().push(window(
                3,
                "app",
                Rect::new(1100.0, 100.0, 300.0, 300.0),
            ));
            desktop
                .displays
                .lock()
                .unwrap()
                .push(display(1, false, SECOND));
            desktop
        }

        fn frame(&self, id: WindowId) -> Rect {
            self.windows
                .lock()
                .unwrap()
                .iter()
                .find(|w| w.id == id)
                .unwrap()
                .frame
        }
    }

    impl WindowBackend for FakeDesktop {
        fn list_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
            Ok(self.windows.lock().unwrap().clone())
        }
        fn managed_windows(&self) -> Result<Vec<WindowInfo>, PlatformError> {
            self.list_windows()
        }
        fn set_frames(&self, frames: &[(WindowId, Rect)]) -> Result<(), PlatformError> {
            for (id, rect) in frames {
                if let Some(w) = self
                    .windows
                    .lock()
                    .unwrap()
                    .iter_mut()
                    .find(|w| w.id == *id)
                {
                    w.frame = *rect;
                }
            }
            Ok(())
        }
        fn focus_window(&self, id: WindowId) -> Result<(), PlatformError> {
            *self.focused.lock().unwrap() = Some(id);
            Ok(())
        }
        fn focused_window(&self) -> Result<Option<WindowId>, PlatformError> {
            Ok(*self.focused.lock().unwrap())
        }
        fn display_area(&self) -> Result<Rect, PlatformError> {
            Ok(AREA)
        }
        fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
            let displays = self.displays.lock().unwrap().clone();
            if displays.is_empty() {
                return Err(PlatformError::Backend("the OS reported no displays".into()));
            }
            Ok(displays)
        }
    }

    fn is_parked(frame: &Rect, areas: &[Rect]) -> bool {
        areas.iter().any(|a| is_parked_on(frame, a))
    }

    fn enabled_engine(desktop: &FakeDesktop) -> TilingEngine {
        let mut engine = TilingEngine::new(&Settings::default());
        engine.set_enabled(desktop, true).unwrap();
        engine
    }

    fn inside(frame: &Rect, area: &Rect) -> bool {
        frame.x >= area.x
            && frame.right() <= area.right()
            && frame.y >= area.y
            && frame.bottom() <= area.bottom()
    }

    #[test]
    fn enabling_tiles_windows_inside_the_display_area() {
        let desktop = FakeDesktop::with(&[1, 2]);
        enabled_engine(&desktop);
        for id in [1, 2] {
            assert!(inside(&desktop.frame(id), &AREA));
        }
        assert!(!desktop.frame(1).intersects(&desktop.frame(2)));
    }

    #[test]
    fn switching_workspace_parks_windows_and_switching_back_restores_a_tile() {
        let desktop = FakeDesktop::with(&[1, 2]);
        let mut engine = enabled_engine(&desktop);
        engine.switch_workspace(&desktop, 2).unwrap();
        for id in [1, 2] {
            assert!(
                is_parked(&desktop.frame(id), &[AREA]),
                "window {id} should be parked"
            );
        }
        engine.switch_workspace(&desktop, 1).unwrap();
        for id in [1, 2] {
            assert!(
                !is_parked(&desktop.frame(id), &[AREA]),
                "window {id} should be visible"
            );
        }
    }

    #[test]
    fn move_to_workspace_hides_only_that_window() {
        let desktop = FakeDesktop::with(&[1, 2]);
        let mut engine = enabled_engine(&desktop);
        engine.move_to_workspace(&desktop, 3).unwrap();
        assert!(is_parked(&desktop.frame(1), &[AREA]));
        assert!(!is_parked(&desktop.frame(2), &[AREA]));
    }

    #[test]
    fn disabling_restores_every_window_to_its_pre_tiling_frame() {
        let desktop = FakeDesktop::with(&[1, 2]);
        let mut engine = enabled_engine(&desktop);
        let original = Rect::new(100.0, 100.0, 300.0, 300.0);
        engine.switch_workspace(&desktop, 2).unwrap();
        engine.set_enabled(&desktop, false).unwrap();
        assert_eq!(desktop.frame(1), original);
        assert_eq!(desktop.frame(2), original);
    }

    #[test]
    fn disabling_works_and_restores_frames_while_no_display_is_available() {
        let desktop = FakeDesktop::with(&[1, 2]);
        let mut engine = enabled_engine(&desktop);
        desktop.displays.lock().unwrap().clear();
        engine.set_enabled(&desktop, false).unwrap();
        assert!(!engine.enabled());
        assert_eq!(desktop.frame(1), Rect::new(100.0, 100.0, 300.0, 300.0));
    }

    #[test]
    fn a_failed_enable_leaves_tiling_disabled() {
        let desktop = FakeDesktop::with(&[1]);
        desktop.displays.lock().unwrap().clear();
        let mut engine = TilingEngine::new(&Settings::default());
        assert!(engine.set_enabled(&desktop, true).is_err());
        assert!(!engine.enabled());
        desktop
            .displays
            .lock()
            .unwrap()
            .push(display(0, true, AREA));
        engine.set_enabled(&desktop, true).unwrap();
        assert!(engine.enabled());
    }

    #[test]
    fn periodic_tick_does_not_flip_back_when_os_focus_is_on_a_parked_window() {
        let desktop = FakeDesktop::with(&[1, 2]);
        let mut engine = enabled_engine(&desktop);
        engine.switch_workspace(&desktop, 2).unwrap(); // empty workspace: OS focus stays on window 1
        engine.tick(&desktop);
        assert_eq!(engine.status().tiling.active_workspace, 2);
    }

    #[test]
    fn commands_are_rejected_while_disabled() {
        let desktop = FakeDesktop::with(&[1]);
        let mut engine = TilingEngine::new(&Settings::default());
        assert!(matches!(
            engine.switch_workspace(&desktop, 2),
            Err(EngineError::Disabled)
        ));
    }

    #[test]
    fn focus_command_raises_the_neighbor() {
        let desktop = FakeDesktop::with(&[1, 2]);
        let mut engine = enabled_engine(&desktop);
        engine.focus(&desktop, Direction::Right).unwrap();
        assert_eq!(desktop.focused_window().unwrap(), Some(2));
    }

    #[test]
    fn a_window_stranded_off_screen_by_a_crashed_run_is_pulled_back() {
        let desktop = FakeDesktop::with(&[1]);
        desktop.windows.lock().unwrap()[0].frame = park_rect(
            &Rect::new(0.0, 0.0, 300.0, 300.0),
            &AREA,
            std::slice::from_ref(&AREA),
        );
        enabled_engine(&desktop);
        assert!(!is_parked(&desktop.frame(1), &[AREA]));
    }

    #[test]
    fn each_display_tiles_its_own_windows() {
        let desktop = FakeDesktop::two_displays();
        let engine = enabled_engine(&desktop);
        assert!(inside(&desktop.frame(1), &AREA));
        assert!(inside(&desktop.frame(2), &AREA));
        assert!(inside(&desktop.frame(3), &SECOND));
        // The lone window on the second display fills it (minus gaps).
        assert!(desktop.frame(3).width > SECOND.width - 40.0);
        let status = engine.status().tiling;
        assert_eq!(status.displays.len(), 2);
        assert_ne!(
            status.displays[0].active_workspace,
            status.displays[1].active_workspace
        );
    }

    #[test]
    fn parking_avoids_the_neighboring_display() {
        let desktop = FakeDesktop::two_displays();
        let mut engine = enabled_engine(&desktop);
        engine.switch_workspace(&desktop, 5).unwrap();
        // Windows 1 and 2 are parked; the right-hand neighbor forces the bottom-left corner.
        for id in [1, 2] {
            let f = desktop.frame(id);
            assert!(is_parked_on(&f, &AREA), "window {id} parked");
            assert!(
                !f.intersects(&SECOND),
                "window {id} must not spill onto display 1"
            );
        }
        assert!(inside(&desktop.frame(3), &SECOND));
    }

    #[test]
    fn focus_display_and_move_to_display_work_across_displays() {
        let desktop = FakeDesktop::two_displays();
        let mut engine = enabled_engine(&desktop);
        engine.focus_display(&desktop, Direction::Right).unwrap();
        assert_eq!(desktop.focused_window().unwrap(), Some(3));
        engine.move_to_display(&desktop, Direction::Left).unwrap();
        assert!(inside(&desktop.frame(3), &AREA));
        assert_eq!(desktop.focused_window().unwrap(), Some(3));
        assert!(matches!(
            engine.focus_display(&desktop, Direction::Up),
            Err(EngineError::Tiling(TilingError::NoDisplayInDirection(_)))
        ));
    }

    #[test]
    fn a_floating_window_keeps_its_relative_position_on_the_other_display() {
        let desktop = FakeDesktop::two_displays();
        desktop.windows.lock().unwrap()[0].app = "Calculator".into();
        let settings = with_rule(Some("Calculator".into()), None);
        let mut engine = TilingEngine::new(&settings);
        engine.set_enabled(&desktop, true).unwrap();
        let before = desktop.frame(1);
        *desktop.focused.lock().unwrap() = Some(1);
        engine.tick(&desktop);
        engine.move_to_display(&desktop, Direction::Right).unwrap();
        let after = desktop.frame(1);
        assert!(inside(&after, &SECOND), "{after:?}");
        assert_eq!(after.width, before.width);
    }

    #[test]
    fn float_rules_keep_matching_windows_out_of_the_layout() {
        let desktop = FakeDesktop::with(&[1, 2]);
        desktop.windows.lock().unwrap()[0].app = "Calculator".into();
        let original = desktop.frame(1);
        let settings = with_rule(Some("calculator".into()), None);
        let mut engine = TilingEngine::new(&settings);
        engine.set_enabled(&desktop, true).unwrap();
        assert_eq!(desktop.frame(1), original);
        assert_eq!(engine.status().tiling.floating, vec![1]);
        // Window 2 is alone in the layout and fills the display.
        assert!(desktop.frame(2).width > AREA.width - 40.0);
    }

    #[test]
    fn reloading_float_rules_floats_and_unfloats_known_windows() {
        let desktop = FakeDesktop::with(&[1, 2]);
        desktop.windows.lock().unwrap()[0].title = "Preferences".into();
        let mut engine = enabled_engine(&desktop);
        assert!(engine.status().tiling.floating.is_empty());
        let settings = with_rule(None, Some("prefer".into()));
        engine.apply_config(&desktop, &settings).unwrap();
        assert_eq!(engine.status().tiling.floating, vec![1]);
        engine.apply_config(&desktop, &Settings::default()).unwrap();
        assert!(engine.status().tiling.floating.is_empty());
    }

    #[test]
    fn unplugging_a_display_pulls_its_windows_onto_the_remaining_one() {
        let desktop = FakeDesktop::two_displays();
        let mut engine = enabled_engine(&desktop);
        desktop.displays.lock().unwrap().truncate(1);
        engine.tick(&desktop);
        for id in [1, 2, 3] {
            assert!(inside(&desktop.frame(id), &AREA), "window {id}");
        }
        assert_eq!(engine.status().tiling.displays.len(), 1);
        // Plugging it back in brings the second display back.
        desktop
            .displays
            .lock()
            .unwrap()
            .push(display(1, false, SECOND));
        engine.tick(&desktop);
        assert_eq!(engine.status().tiling.displays.len(), 2);
    }

    #[test]
    fn config_changes_apply_to_the_running_engine() {
        let desktop = FakeDesktop::with(&[1, 2]);
        let mut engine = enabled_engine(&desktop);
        let mut settings = Settings::default();
        settings.tiling.gap = 40.0;
        settings.tiling.outer_gap = 40.0;
        engine.apply_config(&desktop, &settings).unwrap();
        assert!(desktop.frame(1).x >= AREA.x + 40.0 - 0.5);
    }

    #[test]
    fn resize_and_balance_change_the_main_ratio() {
        let desktop = FakeDesktop::with(&[1, 2]);
        let mut engine = enabled_engine(&desktop);
        let ratio = |e: &TilingEngine| e.status().tiling.workspaces[0].main_ratio;
        let base = ratio(&engine);
        engine.resize(&desktop, Direction::Right, 0.1).unwrap();
        assert!(ratio(&engine) > base);
        engine.balance(&desktop).unwrap();
        assert!((ratio(&engine) - base).abs() < 1e-9);
        assert!(engine.resize(&desktop, Direction::Left, 0.0).is_err());
    }

    #[test]
    fn locate_assigns_the_nearest_display_to_stranded_windows() {
        let displays = [display(0, true, AREA), display(1, false, SECOND)];
        let far_right = Rect::new(5000.0, 100.0, 200.0, 200.0);
        assert_eq!(locate(&far_right, &displays), Some((1, false)));
        assert_eq!(locate(&far_right, &[]), None);
    }

    #[test]
    fn a_parked_window_the_os_clamped_upward_is_still_parked() {
        let displays = [display(0, true, AREA)];
        let clamped = Rect::new(AREA.right() - 1.0, AREA.bottom() - 52.0, 744.0, 933.0);
        assert_eq!(locate(&clamped, &displays), Some((0, true)));
        let pulled_in_both_axes =
            Rect::new(AREA.right() - 62.0, AREA.bottom() - 77.0, 627.0, 382.0);
        assert_eq!(locate(&pulled_in_both_axes, &displays), Some((0, true)));
        let left_corner = Rect::new(AREA.x - 600.0, AREA.bottom() - 77.0, 627.0, 382.0);
        assert_eq!(locate(&left_corner, &displays), Some((0, true)));
        let on_screen = Rect::new(AREA.right() - 400.0, AREA.bottom() - 52.0, 744.0, 933.0);
        assert_eq!(locate(&on_screen, &displays), Some((0, false)));
    }

    #[test]
    fn a_window_on_a_diagonal_display_is_not_mistaken_for_parked() {
        let below_right = Rect::new(1000.0, 900.0, 800.0, 600.0);
        let displays = [
            display(0, true, Rect::new(0.0, 0.0, 1000.0, 900.0)),
            display(1, false, below_right),
        ];
        let frame = Rect::new(1100.0, 950.0, 300.0, 300.0);
        assert_eq!(locate(&frame, &displays), Some((1, false)));
    }
}
