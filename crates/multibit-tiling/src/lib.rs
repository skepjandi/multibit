//! Workspace, display and focus state for the tiling window manager. Pure state machine: feed
//! it the displays and windows currently present, ask it where each window should go. The OS
//! is never touched here.
//!
//! # Model (AeroSpace-like)
//!
//! * Workspaces are numbered globally `1..=N`. Each belongs to a *home display* (the display it
//!   was last shown on) and every display shows exactly one workspace at a time.
//! * Switching to a workspace that is visible on another display just focuses that display.
//!   Switching to a hidden workspace shows it on the focused display (the workspace that was
//!   there becomes hidden, still homed on that display).
//! * A new window joins the workspace shown on the display that contains its center.
//! * Floating windows belong to no workspace: they are never moved by layouts and never hidden.
//! * Display hot-unplug: the removed display's visible windows are merged into the workspace
//!   shown on the first remaining display, and its other workspaces are re-homed there, so no
//!   window is ever lost.

use multibit_layout::{compute, Layout, Params, Rect};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

pub type WindowId = u64;
pub type DisplayId = u64;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TilingError {
    #[error("workspace {0} does not exist (valid: 1..={1})")]
    NoSuchWorkspace(usize, usize),
    #[error("no focused window")]
    NoFocusedWindow,
    #[error("no display to the {0}")]
    NoDisplayInDirection(&'static str),
    #[error("no displays are available")]
    NoDisplays,
    #[error("floating windows are on every workspace; tile the window first")]
    Floating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    pub fn parse(name: &str) -> Option<Direction> {
        match name {
            "left" => Some(Direction::Left),
            "right" => Some(Direction::Right),
            "up" => Some(Direction::Up),
            "down" => Some(Direction::Down),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Direction::Left => "left",
            Direction::Right => "right",
            Direction::Up => "up",
            Direction::Down => "down",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub workspaces: usize,
    pub layout: Layout,
    pub params: Params,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            workspaces: 10,
            layout: Layout::Dwindle,
            params: Params::default(),
        }
    }
}

/// A display as reported by the OS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplaySpec {
    pub id: DisplayId,
    pub primary: bool,
    pub area: Rect,
}

/// A window the OS currently reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Present {
    pub id: WindowId,
    /// Display that contains the window (or the one it is parked on).
    pub display: DisplayId,
    /// The window sits in a parking spot, so `display` says nothing about where the user put it.
    pub parked: bool,
    /// Only consulted the first time the window is seen: start it floating.
    pub float_rule: bool,
}

/// Result of moving the focused window to another display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayMove {
    pub window: WindowId,
    /// Floating windows are not in a workspace; the caller must translate their frame.
    pub floating: bool,
    pub from: DisplayId,
    pub to: DisplayId,
}

#[derive(Debug, Clone)]
struct Space {
    windows: Vec<WindowId>,
    layout: Layout,
    focused: Option<WindowId>,
    display: DisplayId,
    ratio: f64,
}

#[derive(Debug, Clone)]
struct DisplayState {
    id: DisplayId,
    primary: bool,
    area: Rect,
    active: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceStatus {
    pub index: usize,
    pub display: DisplayId,
    pub layout: Layout,
    pub main_ratio: f64,
    pub windows: Vec<WindowId>,
    pub focused: Option<WindowId>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DisplayStatus {
    pub id: DisplayId,
    pub primary: bool,
    pub area: Rect,
    pub active_workspace: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// Workspace shown on the focused display (0 while no display is known).
    pub active_workspace: usize,
    pub focused_display: Option<DisplayId>,
    pub displays: Vec<DisplayStatus>,
    pub workspaces: Vec<WorkspaceStatus>,
    pub floating: Vec<WindowId>,
}

pub struct Tiler {
    config: Config,
    displays: Vec<DisplayState>,
    spaces: Vec<Space>,
    focused_display: Option<DisplayId>,
    floating: HashSet<WindowId>,
    /// Windows the user floated or tiled by hand; float rules never override them.
    manual: HashSet<WindowId>,
    /// Windows floating because of a rule.
    by_rule: HashSet<WindowId>,
    /// Focus is on a floating window (they are in no workspace).
    floating_focus: Option<WindowId>,
    /// Last non-parked display each window was observed on.
    seen: HashMap<WindowId, DisplayId>,
    /// Windows that exist but cannot be observed or moved now (another native desktop,
    /// minimized, hidden app). They keep their workspace but take no part in the layout, so the
    /// windows that can be seen fill the screen.
    unreachable: HashSet<WindowId>,
}

fn new_space(config: &Config, display: DisplayId) -> Space {
    Space {
        windows: Vec::new(),
        layout: config.layout,
        focused: None,
        display,
        ratio: config.params.main_ratio,
    }
}

impl Tiler {
    /// A tiler with no displays; call [`Tiler::set_displays`] before anything else.
    pub fn new(config: Config) -> Self {
        let count = config.workspaces.max(1);
        Self {
            spaces: (0..count).map(|_| new_space(&config, 0)).collect(),
            config,
            displays: Vec::new(),
            focused_display: None,
            floating: HashSet::new(),
            manual: HashSet::new(),
            by_rule: HashSet::new(),
            floating_focus: None,
            seen: HashMap::new(),
            unreachable: HashSet::new(),
        }
    }

    pub fn config(&self) -> Config {
        self.config
    }

    /// Apply new settings live. Workspaces still on the previous default layout/ratio follow
    /// the new default; ones the user changed keep theirs. Surplus workspaces are dropped only
    /// when empty and hidden.
    pub fn set_config(&mut self, config: Config) {
        let old = std::mem::replace(&mut self.config, config);
        let first = self.displays.first().map_or(0, |d| d.id);
        let want = config.workspaces.max(1);
        while self.spaces.len() < want {
            self.spaces.push(new_space(&config, first));
        }
        while self.spaces.len() > want {
            let last = self.spaces.len() - 1;
            if self.spaces[last].windows.is_empty() && self.visible_on(last).is_none() {
                self.spaces.pop();
            } else {
                break;
            }
        }
        for space in &mut self.spaces {
            if space.layout == old.layout {
                space.layout = config.layout;
            }
            if (space.ratio - old.params.main_ratio).abs() < 1e-9 {
                space.ratio = config.params.main_ratio;
            }
        }
    }

    fn display_index(&self, id: DisplayId) -> Option<usize> {
        self.displays.iter().position(|d| d.id == id)
    }

    /// Index of the display showing workspace `ws`.
    fn visible_on(&self, ws: usize) -> Option<usize> {
        self.displays.iter().position(|d| d.active == ws)
    }

    fn focused_index(&self) -> Option<usize> {
        self.focused_display.and_then(|id| self.display_index(id))
    }

    fn active_ws(&self) -> Option<usize> {
        self.focused_index().map(|i| self.displays[i].active)
    }

    fn workspace_of(&self, id: WindowId) -> Option<usize> {
        self.spaces.iter().position(|s| s.windows.contains(&id))
    }

    /// Reconcile with the connected displays (primary first). An empty slice is ignored: it is
    /// a transient state while the OS reconfigures.
    pub fn set_displays(&mut self, specs: &[DisplaySpec]) {
        let Some(fallback) = specs.first().copied() else {
            return;
        };
        // Drop displays that vanished, merging their visible windows into the fallback.
        let gone: Vec<DisplayState> = self
            .displays
            .iter()
            .filter(|d| !specs.iter().any(|s| s.id == d.id))
            .cloned()
            .collect();
        let had_fallback = self.display_index(fallback.id).is_some();
        let mut kept: Vec<DisplayState> = Vec::new();
        for spec in specs {
            if let Some(existing) = self.displays.iter().find(|d| d.id == spec.id) {
                kept.push(DisplayState {
                    primary: spec.primary,
                    area: spec.area,
                    ..existing.clone()
                });
            }
        }
        let was_focused_gone = self
            .focused_display
            .is_some_and(|f| gone.iter().any(|d| d.id == f));
        self.displays = kept;
        for removed in &gone {
            // Re-home every workspace that lived there.
            for space in &mut self.spaces {
                if space.display == removed.id {
                    space.display = fallback.id;
                }
            }
            if let Some(target) = self
                .display_index(fallback.id)
                .map(|i| self.displays[i].active)
            {
                if removed.active != target {
                    let moved = std::mem::take(&mut self.spaces[removed.active].windows);
                    self.spaces[removed.active].focused = None;
                    let dest = &mut self.spaces[target];
                    dest.windows.extend(moved);
                    if dest.focused.is_none() {
                        dest.focused = dest.windows.first().copied();
                    }
                }
            } else if !had_fallback {
                // The fallback is itself new; its workspace is picked below, after which the
                // orphaned windows join it.
                continue;
            }
        }
        let orphans: Vec<WindowId> = if !had_fallback && !gone.is_empty() {
            gone.iter()
                .flat_map(|d| std::mem::take(&mut self.spaces[d.active].windows))
                .collect()
        } else {
            Vec::new()
        };
        for spec in specs {
            if self.display_index(spec.id).is_some() {
                continue;
            }
            let active = self.pick_workspace_for_new_display();
            self.spaces[active].display = spec.id;
            self.displays.push(DisplayState {
                id: spec.id,
                primary: spec.primary,
                area: spec.area,
                active,
            });
        }
        // Keep display order as the OS reported it (primary first).
        let order: Vec<DisplayId> = specs.iter().map(|s| s.id).collect();
        self.displays
            .sort_by_key(|d| order.iter().position(|id| *id == d.id));
        if !orphans.is_empty() {
            if let Some(i) = self.display_index(fallback.id) {
                let ws = self.displays[i].active;
                let dest = &mut self.spaces[ws];
                dest.windows.extend(orphans);
                if dest.focused.is_none() {
                    dest.focused = dest.windows.first().copied();
                }
            }
        }
        let known: HashSet<DisplayId> = self.displays.iter().map(|d| d.id).collect();
        for space in &mut self.spaces {
            if !known.contains(&space.display) {
                space.display = fallback.id;
            }
        }
        if self.focused_index().is_none() || was_focused_gone {
            self.focused_display = Some(fallback.id);
        }
    }

    fn pick_workspace_for_new_display(&mut self) -> usize {
        let free = |t: &Tiler, ws: usize| t.visible_on(ws).is_none();
        if let Some(ws) =
            (0..self.spaces.len()).find(|&ws| free(self, ws) && self.spaces[ws].windows.is_empty())
        {
            return ws;
        }
        if let Some(ws) = (0..self.spaces.len()).find(|&ws| free(self, ws)) {
            return ws;
        }
        self.spaces.push(new_space(&self.config, 0));
        self.spaces.len() - 1
    }

    fn push_window(&mut self, ws: usize, id: WindowId) {
        let space = &mut self.spaces[ws];
        space.windows.push(id);
        space.focused.get_or_insert(id);
    }

    fn remove_window(&mut self, id: WindowId) {
        for space in &mut self.spaces {
            if space.windows.contains(&id) {
                space.windows.retain(|w| *w != id);
                if space.focused == Some(id) {
                    space.focused = space.windows.first().copied();
                }
            }
        }
    }

    /// Reconcile with the windows that currently exist: drop vanished ones, add new ones to
    /// the workspace shown on their display, follow windows the user dragged to another
    /// display. `unreachable` windows exist but cannot be observed right now (another native
    /// desktop); they keep their workspace and flags.
    pub fn sync(&mut self, present: &[Present]) {
        self.sync_with(present, &[]);
    }

    pub fn sync_with(&mut self, present: &[Present], unreachable: &[WindowId]) {
        let mut ids: HashSet<WindowId> = present.iter().map(|p| p.id).collect();
        ids.extend(unreachable.iter().copied());
        self.unreachable = unreachable.iter().copied().collect();
        for space in &mut self.spaces {
            space.windows.retain(|id| ids.contains(id));
            if space.focused.is_some_and(|id| !ids.contains(&id)) {
                space.focused = space.windows.first().copied();
            }
        }
        self.floating.retain(|id| ids.contains(id));
        self.manual.retain(|id| ids.contains(id));
        self.by_rule.retain(|id| ids.contains(id));
        self.seen.retain(|id, _| ids.contains(id));
        if self.floating_focus.is_some_and(|id| !ids.contains(&id)) {
            self.floating_focus = None;
        }
        let Some(first) = self.displays.first().map(|d| d.id) else {
            return;
        };
        let known: HashMap<WindowId, usize> = self
            .spaces
            .iter()
            .enumerate()
            .flat_map(|(i, s)| s.windows.iter().map(move |w| (*w, i)))
            .collect();
        for p in present {
            let observed = if self.display_index(p.display).is_some() {
                p.display
            } else {
                first
            };
            if let Some(&ws) = known.get(&p.id) {
                if p.parked {
                    continue;
                }
                let prev = self.seen.insert(p.id, observed);
                if prev.is_some() && prev != Some(observed) {
                    // Only a window in a visible workspace can have been dragged by the user.
                    if let (Some(vis), Some(target)) =
                        (self.visible_on(ws), self.display_index(observed))
                    {
                        if vis != target {
                            let dest = self.displays[target].active;
                            self.remove_window(p.id);
                            self.push_window(dest, p.id);
                        }
                    }
                }
            } else if self.floating.contains(&p.id) {
                if !p.parked {
                    self.seen.insert(p.id, observed);
                }
            } else if p.float_rule {
                self.floating.insert(p.id);
                self.by_rule.insert(p.id);
                if !p.parked {
                    self.seen.insert(p.id, observed);
                }
            } else if let Some(i) = self.display_index(observed) {
                let ws = self.displays[i].active;
                self.push_window(ws, p.id);
                if !p.parked {
                    self.seen.insert(p.id, observed);
                }
            }
        }
    }

    /// Re-evaluate float rules for known windows (after a config reload). Windows the user
    /// floated or tiled by hand are left alone.
    pub fn set_rule_floats(&mut self, wanted: &[(WindowId, bool)]) {
        for &(id, float) in wanted {
            if self.manual.contains(&id) {
                continue;
            }
            if float && !self.floating.contains(&id) {
                self.remove_window(id);
                self.floating.insert(id);
                self.by_rule.insert(id);
            } else if !float && self.by_rule.remove(&id) {
                self.floating.remove(&id);
                self.retile(id);
            }
        }
    }

    /// Put a window back into the workspace shown on the display it was last seen on.
    fn retile(&mut self, id: WindowId) {
        let display = self
            .seen
            .get(&id)
            .copied()
            .and_then(|d| self.display_index(d))
            .or_else(|| self.focused_index());
        if let Some(i) = display {
            let ws = self.displays[i].active;
            self.push_window(ws, id);
        }
    }

    /// The OS reports `id` as focused. If it lives on a hidden workspace, that workspace is
    /// shown on its home display.
    pub fn note_focus(&mut self, id: WindowId) {
        if self.floating.contains(&id) {
            self.floating_focus = Some(id);
            if let Some(i) = self.seen.get(&id).and_then(|d| self.display_index(*d)) {
                self.focused_display = Some(self.displays[i].id);
            }
            return;
        }
        let Some(ws) = self.workspace_of(id) else {
            return;
        };
        self.floating_focus = None;
        let display = match self.visible_on(ws) {
            Some(i) => i,
            None => {
                let home = self.display_index(self.spaces[ws].display).unwrap_or(0);
                if self.displays.is_empty() {
                    return;
                }
                self.displays[home].active = ws;
                home
            }
        };
        self.focused_display = Some(self.displays[display].id);
        self.spaces[ws].focused = Some(id);
    }

    /// Tiled focus of the focused display's workspace.
    pub fn focused(&self) -> Option<WindowId> {
        self.spaces[self.active_ws()?].focused
    }

    /// The window commands act on: the focused floating window, else the tiled focus.
    fn target(&self) -> Option<WindowId> {
        self.floating_focus.or_else(|| self.focused())
    }

    /// Workspace shown on the focused display, 1-based (0 without displays).
    pub fn active_workspace(&self) -> usize {
        self.active_ws().map_or(0, |ws| ws + 1)
    }

    pub fn focused_display(&self) -> Option<DisplayId> {
        self.focused_index().map(|i| self.displays[i].id)
    }

    /// Target rectangles for the tiled windows of every display's visible workspace.
    pub fn placements(&self) -> Vec<(WindowId, Rect)> {
        self.displays
            .iter()
            .flat_map(|d| self.display_placements(d))
            .collect()
    }

    fn display_placements(&self, display: &DisplayState) -> Vec<(WindowId, Rect)> {
        let space = &self.spaces[display.active];
        let params = Params {
            main_ratio: space.ratio,
            ..self.config.params
        };
        let windows: Vec<WindowId> = space
            .windows
            .iter()
            .copied()
            .filter(|id| !self.unreachable.contains(id))
            .collect();
        let rects = compute(space.layout, display.area, windows.len(), params);
        windows.into_iter().zip(rects).collect()
    }

    /// Windows of hidden workspaces with the display they are homed on; they must be moved
    /// out of sight.
    pub fn hidden(&self) -> Vec<(WindowId, DisplayId)> {
        self.spaces
            .iter()
            .enumerate()
            .filter(|(i, _)| self.visible_on(*i).is_none())
            .flat_map(|(_, s)| s.windows.iter().map(|w| (*w, s.display)))
            .collect()
    }

    pub fn is_floating(&self, id: WindowId) -> bool {
        self.floating.contains(&id)
    }

    fn check(&self, workspace: usize) -> Result<usize, TilingError> {
        if (1..=self.spaces.len()).contains(&workspace) {
            Ok(workspace - 1)
        } else {
            Err(TilingError::NoSuchWorkspace(workspace, self.spaces.len()))
        }
    }

    /// Switch to workspace `workspace` (1-based). Returns the window to focus there.
    pub fn switch_workspace(&mut self, workspace: usize) -> Result<Option<WindowId>, TilingError> {
        let ws = self.check(workspace)?;
        let focused = self.focused_index().ok_or(TilingError::NoDisplays)?;
        match self.visible_on(ws) {
            Some(shown) => self.focused_display = Some(self.displays[shown].id),
            None => {
                self.spaces[ws].display = self.displays[focused].id;
                self.displays[focused].active = ws;
            }
        }
        self.floating_focus = None;
        let space = &mut self.spaces[ws];
        if space.focused.is_none() {
            space.focused = space.windows.first().copied();
        }
        Ok(space.focused)
    }

    /// Move the focused window to `workspace` (1-based); stay on the current workspace.
    pub fn move_focused_to(&mut self, workspace: usize) -> Result<(), TilingError> {
        let target = self.check(workspace)?;
        let id = self.target().ok_or(TilingError::NoFocusedWindow)?;
        if self.floating.contains(&id) {
            return Err(TilingError::Floating);
        }
        if self.workspace_of(id) == Some(target) {
            return Ok(());
        }
        self.remove_window(id);
        self.push_window(target, id);
        self.spaces[target].focused = Some(id);
        Ok(())
    }

    pub fn set_layout(&mut self, layout: Layout) {
        if let Some(ws) = self.active_ws() {
            self.spaces[ws].layout = layout;
        }
    }

    pub fn cycle_layout(&mut self) -> Option<Layout> {
        let ws = self.active_ws()?;
        self.spaces[ws].layout = self.spaces[ws].layout.next();
        Some(self.spaces[ws].layout)
    }

    pub fn layout(&self) -> Option<Layout> {
        self.active_ws().map(|ws| self.spaces[ws].layout)
    }

    /// Nearest tiled window in `direction` from the focused one, on the focused display.
    fn neighbor(&self, direction: Direction) -> Option<WindowId> {
        let focused = self.focused()?;
        let display = &self.displays[self.focused_index()?];
        let placements = self.display_placements(display);
        let (_, from) = placements.iter().find(|(id, _)| *id == focused)?;
        let (fx, fy) = from.center();
        placements
            .iter()
            .filter(|(id, _)| *id != focused)
            .filter_map(|(id, rect)| {
                let (cx, cy) = rect.center();
                score(direction, (fx, fy), (cx, cy)).map(|s| (*id, s))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    /// The display nearest to the focused one in `direction`.
    fn adjacent_display(&self, direction: Direction) -> Option<usize> {
        let from = self.focused_index()?;
        let origin = self.displays[from].area.center();
        self.displays
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != from)
            .filter_map(|(i, d)| score(direction, origin, d.area.center()).map(|s| (i, s)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn focus_on_display(&mut self, index: usize) -> Option<WindowId> {
        self.focused_display = Some(self.displays[index].id);
        self.floating_focus = None;
        let space = &mut self.spaces[self.displays[index].active];
        if space.focused.is_none() {
            space.focused = space.windows.first().copied();
        }
        space.focused
    }

    /// Move focus; returns the newly focused window. Past the edge of a display, focus
    /// continues on the adjacent display.
    pub fn focus_direction(&mut self, direction: Direction) -> Option<WindowId> {
        if let Some(target) = self.neighbor(direction) {
            let ws = self.active_ws()?;
            self.spaces[ws].focused = Some(target);
            self.floating_focus = None;
            return Some(target);
        }
        let next = self.adjacent_display(direction)?;
        self.focus_on_display(next)
    }

    /// Focus the display in `direction`; returns the window to focus there, if any.
    pub fn focus_display(&mut self, direction: Direction) -> Result<Option<WindowId>, TilingError> {
        let next = self
            .adjacent_display(direction)
            .ok_or(TilingError::NoDisplayInDirection(direction.name()))?;
        Ok(self.focus_on_display(next))
    }

    /// Send the focused window to the workspace shown on the display in `direction`; focus
    /// follows the window.
    pub fn move_focused_to_display(
        &mut self,
        direction: Direction,
    ) -> Result<DisplayMove, TilingError> {
        let id = self.target().ok_or(TilingError::NoFocusedWindow)?;
        let from = self.focused_index().ok_or(TilingError::NoDisplays)?;
        let to = self
            .adjacent_display(direction)
            .ok_or(TilingError::NoDisplayInDirection(direction.name()))?;
        let (from_id, to_id) = (self.displays[from].id, self.displays[to].id);
        let floating = self.floating.contains(&id);
        if !floating {
            let ws = self.displays[to].active;
            self.remove_window(id);
            self.push_window(ws, id);
            self.spaces[ws].focused = Some(id);
            self.floating_focus = None;
        }
        self.focused_display = Some(to_id);
        Ok(DisplayMove {
            window: id,
            floating,
            from: from_id,
            to: to_id,
        })
    }

    /// Swap the focused window with its neighbor; focus stays with the moved window.
    pub fn swap_direction(&mut self, direction: Direction) -> bool {
        let (Some(focused), Some(target), Some(ws)) =
            (self.focused(), self.neighbor(direction), self.active_ws())
        else {
            return false;
        };
        let windows = &mut self.spaces[ws].windows;
        let (Some(a), Some(b)) = (
            windows.iter().position(|w| *w == focused),
            windows.iter().position(|w| *w == target),
        ) else {
            return false;
        };
        windows.swap(a, b);
        true
    }

    /// Float or re-tile the focused window. Returns its id and whether it now floats.
    pub fn toggle_float(&mut self) -> Result<(WindowId, bool), TilingError> {
        let id = self.target().ok_or(TilingError::NoFocusedWindow)?;
        self.manual.insert(id);
        self.by_rule.remove(&id);
        if self.floating.remove(&id) {
            self.retile(id);
            if let Some(ws) = self.workspace_of(id) {
                self.spaces[ws].focused = Some(id);
            }
            self.floating_focus = None;
            return Ok((id, false));
        }
        self.remove_window(id);
        self.floating.insert(id);
        self.floating_focus = Some(id);
        Ok((id, true))
    }

    /// Move the divider of the focused workspace: `right`/`down` grow the main pane,
    /// `left`/`up` shrink it. Returns the new ratio.
    pub fn resize(&mut self, direction: Direction, amount: f64) -> Result<f64, TilingError> {
        let ws = self.active_ws().ok_or(TilingError::NoDisplays)?;
        let delta = match direction {
            Direction::Right | Direction::Down => amount,
            Direction::Left | Direction::Up => -amount,
        };
        let space = &mut self.spaces[ws];
        space.ratio = (space.ratio + delta).clamp(0.1, 0.9);
        Ok(space.ratio)
    }

    /// Reset the focused workspace's ratio to the configured default.
    pub fn balance(&mut self) -> Result<(), TilingError> {
        let ws = self.active_ws().ok_or(TilingError::NoDisplays)?;
        self.spaces[ws].ratio = self.config.params.main_ratio;
        Ok(())
    }

    pub fn status(&self) -> Status {
        let mut floating: Vec<WindowId> = self.floating.iter().copied().collect();
        floating.sort_unstable();
        Status {
            active_workspace: self.active_workspace(),
            focused_display: self.focused_display(),
            displays: self
                .displays
                .iter()
                .map(|d| DisplayStatus {
                    id: d.id,
                    primary: d.primary,
                    area: d.area,
                    active_workspace: d.active + 1,
                })
                .collect(),
            workspaces: self
                .spaces
                .iter()
                .enumerate()
                .map(|(i, s)| WorkspaceStatus {
                    index: i + 1,
                    display: s.display,
                    layout: s.layout,
                    main_ratio: s.ratio,
                    windows: s.windows.clone(),
                    focused: s.focused,
                })
                .collect(),
            floating,
        }
    }
}

/// Distance-like score of `to` as seen from `from` in `direction`; `None` if it is not that
/// way. Off-axis offset counts double so straight neighbors win.
fn score(direction: Direction, (fx, fy): (f64, f64), (cx, cy): (f64, f64)) -> Option<f64> {
    let (along, across) = match direction {
        Direction::Left => (fx - cx, (fy - cy).abs()),
        Direction::Right => (cx - fx, (fy - cy).abs()),
        Direction::Up => (fy - cy, (fx - cx).abs()),
        Direction::Down => (cy - fy, (fx - cx).abs()),
    };
    (along > 0.5).then_some(along + 2.0 * across)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config {
            params: Params {
                gap: 0.0,
                outer_gap: 0.0,
                main_ratio: 0.5,
            },
            ..Config::default()
        }
    }

    fn spec(id: DisplayId, x: f64, primary: bool) -> DisplaySpec {
        DisplaySpec {
            id,
            primary,
            area: Rect::new(x, 0.0, 1000.0, 1000.0),
        }
    }

    fn present(id: WindowId, display: DisplayId) -> Present {
        Present {
            id,
            display,
            parked: false,
            float_rule: false,
        }
    }

    fn tiler(windows: &[WindowId]) -> Tiler {
        let mut t = Tiler::new(cfg());
        t.set_displays(&[spec(1, 0.0, true)]);
        let p: Vec<Present> = windows.iter().map(|w| present(*w, 1)).collect();
        t.sync(&p);
        t
    }

    /// Two displays side by side: 1 at x=0 (primary), 2 at x=1000.
    fn two(on1: &[WindowId], on2: &[WindowId]) -> Tiler {
        let mut t = Tiler::new(cfg());
        t.set_displays(&[spec(1, 0.0, true), spec(2, 1000.0, false)]);
        let mut p: Vec<Present> = on1.iter().map(|w| present(*w, 1)).collect();
        p.extend(on2.iter().map(|w| present(*w, 2)));
        t.sync(&p);
        t
    }

    fn ids(t: &Tiler) -> Vec<WindowId> {
        t.placements().iter().map(|p| p.0).collect()
    }

    fn hidden_ids(t: &Tiler) -> Vec<WindowId> {
        t.hidden().iter().map(|p| p.0).collect()
    }

    #[test]
    fn new_windows_land_on_the_active_workspace_and_first_one_is_focused() {
        let t = tiler(&[1, 2, 3]);
        assert_eq!(t.placements().len(), 3);
        assert_eq!(t.focused(), Some(1));
        assert!(t.hidden().is_empty());
    }

    #[test]
    fn vanished_windows_are_removed_and_focus_moves_on() {
        let mut t = tiler(&[1, 2]);
        t.sync(&[present(2, 1)]);
        assert_eq!(t.focused(), Some(2));
        assert_eq!(t.placements().len(), 1);
    }

    #[test]
    fn move_to_workspace_hides_the_window_until_you_switch() {
        let mut t = tiler(&[1, 2]);
        t.move_focused_to(3).unwrap();
        assert_eq!(hidden_ids(&t), vec![1]);
        assert_eq!(t.placements().len(), 1);
        assert_eq!(t.switch_workspace(3).unwrap(), Some(1));
        assert_eq!(hidden_ids(&t), vec![2]);
    }

    #[test]
    fn windows_appearing_later_join_the_workspace_you_are_on() {
        let mut t = tiler(&[1]);
        t.switch_workspace(2).unwrap();
        t.sync(&[present(1, 1), present(9, 1)]);
        assert_eq!(ids(&t), vec![9]);
    }

    #[test]
    fn rejects_unknown_workspaces() {
        let mut t = tiler(&[1]);
        assert_eq!(
            t.switch_workspace(0),
            Err(TilingError::NoSuchWorkspace(0, 10))
        );
        assert_eq!(
            t.switch_workspace(11),
            Err(TilingError::NoSuchWorkspace(11, 10))
        );
    }

    #[test]
    fn focus_follows_geometry() {
        let mut t = tiler(&[1, 2]); // dwindle: 1 on the left, 2 on the right
        assert_eq!(t.focus_direction(Direction::Right), Some(2));
        assert_eq!(t.focus_direction(Direction::Right), None);
        assert_eq!(t.focus_direction(Direction::Left), Some(1));
    }

    #[test]
    fn swap_exchanges_positions_and_keeps_focus_on_the_moved_window() {
        let mut t = tiler(&[1, 2]);
        assert!(t.swap_direction(Direction::Right));
        assert_eq!(t.placements()[0].0, 2);
        assert_eq!(t.focused(), Some(1));
        let rect_of = |t: &Tiler, id| t.placements().into_iter().find(|p| p.0 == id).unwrap().1;
        assert!(rect_of(&t, 1).x > rect_of(&t, 2).x);
    }

    #[test]
    fn floating_windows_leave_the_layout_survive_sync_and_can_be_tiled_again() {
        let mut t = tiler(&[1, 2]);
        assert_eq!(t.toggle_float().unwrap(), (1, true));
        t.sync(&[present(1, 1), present(2, 1)]);
        assert_eq!(ids(&t), vec![2]);
        assert!(t.is_floating(1));
        assert!(t.hidden().is_empty());
        // Focus is still on the floating window, so toggling again tiles it.
        assert_eq!(t.toggle_float().unwrap(), (1, false));
        assert_eq!(ids(&t).len(), 2);
    }

    #[test]
    fn os_focus_on_a_hidden_window_switches_workspace() {
        let mut t = tiler(&[1, 2]);
        t.move_focused_to(2).unwrap();
        t.note_focus(1);
        assert_eq!(t.active_workspace(), 2);
    }

    #[test]
    fn toggle_float_without_a_window_is_an_error() {
        let mut t = tiler(&[]);
        assert_eq!(t.toggle_float(), Err(TilingError::NoFocusedWindow));
    }

    #[test]
    fn each_display_shows_its_own_workspace_and_windows_join_their_display() {
        let t = two(&[1], &[2, 3]);
        let st = t.status();
        assert_eq!(st.displays.len(), 2);
        assert_eq!(st.displays[0].active_workspace, 1);
        assert_eq!(st.displays[1].active_workspace, 2);
        assert_eq!(st.workspaces[0].windows, vec![1]);
        assert_eq!(st.workspaces[1].windows, vec![2, 3]);
        assert_eq!(st.workspaces[1].display, 2);
        // Window 1 fills display 1, windows 2 and 3 split display 2.
        let p = t.placements();
        assert!(p.iter().find(|p| p.0 == 1).unwrap().1.right() <= 1000.0);
        assert!(p
            .iter()
            .filter(|p| p.0 != 1)
            .all(|p| p.1.x >= 1000.0 && p.1.right() <= 2000.0));
    }

    #[test]
    fn switching_to_a_workspace_shown_elsewhere_just_focuses_that_display() {
        let mut t = two(&[1], &[2]);
        assert_eq!(t.focused_display(), Some(1));
        assert_eq!(t.switch_workspace(2).unwrap(), Some(2));
        assert_eq!(t.focused_display(), Some(2));
        assert!(t.hidden().is_empty());
    }

    #[test]
    fn switching_to_a_hidden_workspace_shows_it_on_the_focused_display() {
        let mut t = two(&[1], &[2]);
        t.move_focused_to(5).unwrap(); // window 1 -> workspace 5 (hidden)
        t.switch_workspace(5).unwrap();
        let st = t.status();
        assert_eq!(st.displays[0].active_workspace, 5);
        assert_eq!(st.workspaces[4].display, 1);
        // The workspace 1 stays homed on display 1 but is hidden now.
        assert_eq!(st.displays[1].active_workspace, 2);
    }

    #[test]
    fn focus_crosses_to_the_adjacent_display_at_the_edge() {
        let mut t = two(&[1], &[2]);
        assert_eq!(t.focus_direction(Direction::Right), Some(2));
        assert_eq!(t.focused_display(), Some(2));
        assert_eq!(t.focus_direction(Direction::Right), None);
        assert_eq!(t.focus_display(Direction::Left).unwrap(), Some(1));
        assert_eq!(
            t.focus_display(Direction::Left),
            Err(TilingError::NoDisplayInDirection("left"))
        );
    }

    #[test]
    fn move_to_display_sends_the_window_and_focus_follows() {
        let mut t = two(&[1, 4], &[2]);
        let m = t.move_focused_to_display(Direction::Right).unwrap();
        assert_eq!((m.window, m.floating, m.from, m.to), (1, false, 1, 2));
        assert_eq!(t.focused_display(), Some(2));
        assert_eq!(t.focused(), Some(1));
        let st = t.status();
        assert_eq!(st.workspaces[0].windows, vec![4]);
        assert_eq!(st.workspaces[1].windows, vec![2, 1]);
        assert_eq!(
            t.move_focused_to_display(Direction::Right).unwrap_err(),
            TilingError::NoDisplayInDirection("right")
        );
    }

    #[test]
    fn floating_windows_move_between_displays_without_joining_a_workspace() {
        let mut t = two(&[1], &[2]);
        t.toggle_float().unwrap();
        let m = t.move_focused_to_display(Direction::Right).unwrap();
        assert!(m.floating);
        assert!(t.is_floating(1));
        assert!(!t.status().workspaces.iter().any(|w| w.windows.contains(&1)));
        assert_eq!(t.move_focused_to(3), Err(TilingError::Floating));
    }

    #[test]
    fn windows_on_another_native_desktop_keep_their_workspace() {
        let mut t = tiler(&[1, 2]);
        t.move_focused_to(3).unwrap();
        let before = t
            .status()
            .workspaces
            .iter()
            .map(|w| w.windows.clone())
            .collect::<Vec<_>>();
        // The user switches macOS Space: only window 2 is observable, 1 is alive but unreachable.
        t.sync_with(&[present(2, 1)], &[1]);
        let after = t
            .status()
            .workspaces
            .iter()
            .map(|w| w.windows.clone())
            .collect::<Vec<_>>();
        assert_eq!(before, after);
    }

    #[test]
    fn unreachable_windows_leave_no_hole_in_the_layout() {
        let mut t = tiler(&[1, 2]);
        t.sync_with(&[present(2, 1)], &[1]);
        let placed = t.placements();
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].0, 2);
        assert_eq!(placed[0].1, spec(1, 0.0, true).area);
        // Back on the first desktop both are laid out again.
        t.sync_with(&[present(1, 1), present(2, 1)], &[]);
        assert_eq!(t.placements().len(), 2);
    }

    #[test]
    fn a_round_trip_through_another_desktop_keeps_every_workspace() {
        let mut t = tiler(&[1, 2, 3]);
        t.move_focused_to(2).unwrap();
        let before = t
            .status()
            .workspaces
            .iter()
            .map(|w| w.windows.clone())
            .collect::<Vec<_>>();
        // Desktop B shows two unrelated windows; A's three are out of reach meanwhile.
        t.sync_with(&[present(10, 1), present(11, 1)], &[1, 2, 3]);
        t.sync_with(&[present(1, 1), present(2, 1), present(3, 1)], &[10, 11]);
        let after = t
            .status()
            .workspaces
            .iter()
            .map(|w| w.windows.clone())
            .collect::<Vec<_>>();
        for (i, windows) in before.iter().enumerate() {
            for w in windows {
                assert!(after[i].contains(w), "window {w} left workspace {}", i + 1);
            }
        }
    }

    #[test]
    fn a_window_dragged_to_another_display_changes_workspace() {
        let mut t = two(&[1, 2], &[3]);
        t.sync(&[present(1, 1), present(2, 2), present(3, 2)]);
        let st = t.status();
        assert_eq!(st.workspaces[0].windows, vec![1]);
        assert_eq!(st.workspaces[1].windows, vec![3, 2]);
    }

    #[test]
    fn a_window_seen_on_another_display_for_the_first_time_is_not_reassigned_by_stale_reads() {
        // After a command moved window 1 to display 2, the old frame still reads display 1.
        let mut t = two(&[1], &[2]);
        t.move_focused_to_display(Direction::Right).unwrap();
        t.sync(&[present(1, 1), present(2, 2)]);
        assert_eq!(t.status().workspaces[1].windows, vec![2, 1]);
    }

    #[test]
    fn unplugging_a_display_merges_its_windows_into_the_remaining_one() {
        let mut t = two(&[1], &[2, 3]);
        t.set_displays(&[spec(1, 0.0, true)]);
        let st = t.status();
        assert_eq!(st.displays.len(), 1);
        assert_eq!(st.workspaces[0].windows, vec![1, 2, 3]);
        assert!(st.workspaces.iter().all(|w| w.display == 1));
        assert_eq!(st.focused_display, Some(1));
        assert_eq!(ids(&t).len(), 3);
    }

    #[test]
    fn hidden_workspaces_of_an_unplugged_display_survive_and_are_rehomed() {
        let mut t = two(&[1], &[2]);
        t.focus_display(Direction::Right).unwrap();
        t.move_focused_to(7).unwrap(); // window 2 hidden on workspace 7
        t.switch_workspace(7).unwrap();
        t.switch_workspace(2).unwrap_or(None);
        t.set_displays(&[spec(1, 0.0, true)]);
        let all: HashSet<WindowId> = t
            .status()
            .workspaces
            .iter()
            .flat_map(|w| w.windows.clone())
            .collect();
        assert_eq!(all, HashSet::from([1, 2]));
    }

    #[test]
    fn plugging_a_display_in_gives_it_an_empty_workspace() {
        let mut t = tiler(&[1, 2]);
        t.set_displays(&[spec(1, 0.0, true), spec(2, 1000.0, false)]);
        let st = t.status();
        assert_eq!(st.displays.len(), 2);
        assert_eq!(st.displays[1].active_workspace, 2);
        assert!(st.workspaces[1].windows.is_empty());
        assert_eq!(st.workspaces[0].windows, vec![1, 2]);
    }

    #[test]
    fn replacing_the_primary_display_keeps_windows() {
        let mut t = tiler(&[1, 2]);
        t.set_displays(&[spec(5, 0.0, true)]);
        let st = t.status();
        assert_eq!(st.displays.len(), 1);
        assert_eq!(st.displays[0].id, 5);
        let all: Vec<WindowId> = st
            .workspaces
            .iter()
            .flat_map(|w| w.windows.clone())
            .collect();
        assert_eq!(all.len(), 2);
        assert_eq!(ids(&t).len(), 2);
    }

    #[test]
    fn an_empty_display_report_is_ignored() {
        let mut t = tiler(&[1]);
        t.set_displays(&[]);
        assert_eq!(t.status().displays.len(), 1);
    }

    #[test]
    fn float_rule_floats_new_windows_but_not_manually_tiled_ones() {
        let mut t = tiler(&[]);
        t.sync(&[Present {
            float_rule: true,
            ..present(1, 1)
        }]);
        assert!(t.is_floating(1));
        t.sync(&[Present {
            float_rule: false,
            ..present(1, 1)
        }]);
        assert!(t.is_floating(1), "rule is only evaluated for new windows");
        t.note_focus(1);
        t.toggle_float().unwrap(); // manual re-tile
        t.set_rule_floats(&[(1, true)]);
        assert!(!t.is_floating(1), "manual choice wins over rules");
    }

    #[test]
    fn reloading_rules_floats_and_retiles_rule_windows() {
        let mut t = tiler(&[1, 2]);
        t.set_rule_floats(&[(1, true)]);
        assert!(t.is_floating(1));
        assert_eq!(ids(&t), vec![2]);
        t.set_rule_floats(&[(1, false)]);
        assert!(!t.is_floating(1));
        assert_eq!(ids(&t).len(), 2);
    }

    #[test]
    fn resize_moves_the_divider_and_balance_resets_it() {
        let mut t = tiler(&[1, 2]);
        let width_of_first = |t: &Tiler| t.placements()[0].1.width;
        assert_eq!(width_of_first(&t), 500.0);
        t.resize(Direction::Right, 0.1).unwrap();
        assert!((width_of_first(&t) - 600.0).abs() < 1e-6);
        t.resize(Direction::Left, 0.3).unwrap();
        assert!((width_of_first(&t) - 300.0).abs() < 1e-6);
        t.resize(Direction::Left, 5.0).unwrap();
        assert!((width_of_first(&t) - 100.0).abs() < 1e-6, "clamped to 0.1");
        t.balance().unwrap();
        assert_eq!(width_of_first(&t), 500.0);
    }

    #[test]
    fn cycle_layout_walks_the_layouts() {
        let mut t = tiler(&[1]);
        assert_eq!(t.cycle_layout(), Some(Layout::Tall));
        assert_eq!(t.layout(), Some(Layout::Tall));
    }

    #[test]
    fn config_reload_updates_untouched_workspaces_and_keeps_customized_ones() {
        let mut t = tiler(&[1]);
        t.set_layout(Layout::Wide);
        t.set_config(Config {
            layout: Layout::Tall,
            workspaces: 12,
            params: Params {
                gap: 0.0,
                outer_gap: 0.0,
                main_ratio: 0.6,
            },
        });
        let st = t.status();
        assert_eq!(st.workspaces.len(), 12);
        assert_eq!(st.workspaces[0].layout, Layout::Wide);
        assert_eq!(st.workspaces[1].layout, Layout::Tall);
        assert_eq!(st.workspaces[1].main_ratio, 0.6);
        t.set_config(Config {
            workspaces: 3,
            ..t.config()
        });
        assert_eq!(t.status().workspaces.len(), 3);
    }

    #[test]
    fn shrinking_the_workspace_count_keeps_occupied_workspaces() {
        let mut t = tiler(&[1]);
        t.move_focused_to(8).unwrap();
        t.set_config(Config {
            workspaces: 3,
            ..t.config()
        });
        assert_eq!(t.status().workspaces.len(), 8);
    }

    #[test]
    fn parked_windows_do_not_drag_workspaces_between_displays() {
        let mut t = two(&[1], &[2]);
        t.move_focused_to(5).unwrap();
        t.sync(&[
            Present {
                parked: true,
                ..present(1, 2)
            },
            present(2, 2),
        ]);
        assert_eq!(t.status().workspaces[4].windows, vec![1]);
    }
}
