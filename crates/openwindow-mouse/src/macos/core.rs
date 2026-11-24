//! The state behind the event tap: the two engines, per-app resolution, drag gestures and
//! button capture. It never touches CoreGraphics events itself; handlers return what to do
//! ([`Outcome`]/[`Cmd`]) so the lock is not held while events are posted.

use super::apps::Frontmost;
use super::gestures::{Momentum, Swipe, Velocity};
use super::keys::{flag_bits, modifiers_from_flags, COMMAND, MODIFIER_MASK};
use super::post::{self, Carry, ScrollPost};
use super::system;
use crate::backend::CapturedButton;
use crate::buttons::{ButtonEngine, ButtonEvent, Effect, Verdict};
use crate::model::{
    Action, Button, DragGesture, Effective, Remap, ScrollMode, ScrollSettings, Settings,
    Smoothness, SystemAction,
};
use crate::scroll::{Frame, Phase, ScrollEngine, Wheel, PX_PER_LINE, ZOOM_PER_LINE};
use std::collections::HashSet;
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::time::Duration;

/// Cadence of scroll animation frames.
pub const FRAME_INTERVAL: Duration = Duration::from_millis(8);

/// Something to do with the OS after the lock is released.
#[derive(Debug, Clone)]
pub enum Cmd {
    Scroll(ScrollPost),
    Click(Button),
    ButtonDown(Button),
    ButtonUp(Button),
    Shortcut(String),
    System(SystemAction),
}

pub struct Outcome {
    /// Swallow the original event instead of passing it on.
    pub drop: bool,
    pub cmds: Vec<Cmd>,
}

impl Outcome {
    fn pass() -> Self {
        Self {
            drop: false,
            cmds: Vec::new(),
        }
    }
}

struct Drag {
    swipe: Swipe,
    velocity: Velocity,
    /// A `Began` scroll frame went out.
    began: bool,
    /// +1 when the content follows the pointer (natural scrolling), -1 otherwise.
    sign: f64,
}

pub struct Core {
    settings: Settings,
    scroll_settings: ScrollSettings,
    remaps: Vec<Remap>,
    /// Effective enable state for the app in front.
    active: bool,
    scroll: ScrollEngine,
    buttons: ButtonEngine,
    front: Arc<Frontmost>,
    front_generation: u64,
    flags: u64,
    /// Modifier flags to strip from posted scroll events (the one that selected the mode).
    scroll_flags_clear: u64,
    carry: Carry,
    /// Buttons whose press was swallowed; their drag events are swallowed too.
    swallowed: HashSet<Button>,
    drag: Option<Drag>,
    momentum: Option<Momentum>,
    capture: Option<SyncSender<CapturedButton>>,
    captured_down: HashSet<Button>,
}

fn modifier_of(settings: &ScrollSettings, mode: ScrollMode) -> Option<crate::model::ModKey> {
    match mode {
        ScrollMode::Horizontal => settings.horizontal_modifier,
        ScrollMode::Zoom => settings.zoom_modifier,
        ScrollMode::Quick => settings.quick_modifier,
        ScrollMode::Precise => settings.precise_modifier,
    }
}

impl Core {
    pub fn new(front: Arc<Frontmost>) -> Self {
        let settings = Settings::default();
        Self {
            scroll_settings: settings.scroll.clone(),
            remaps: Vec::new(),
            active: false,
            scroll: ScrollEngine::new(settings.scroll.clone()),
            buttons: ButtonEngine::new(Vec::new()),
            front_generation: front.generation(),
            front,
            flags: 0,
            scroll_flags_clear: 0,
            carry: Carry::default(),
            swallowed: HashSet::new(),
            drag: None,
            momentum: None,
            capture: None,
            captured_down: HashSet::new(),
            settings,
        }
    }

    // ------------------------------------------------------------ configuration

    pub fn apply_settings(&mut self, settings: Settings) {
        self.settings = settings;
        self.rebuild();
    }

    /// Re-resolves the per-app settings when the frontmost app changed.
    fn sync_app(&mut self) {
        let generation = self.front.generation();
        if generation != self.front_generation {
            self.front_generation = generation;
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        let bundle = self.front.bundle();
        let Effective {
            enabled,
            scroll,
            buttons,
        } = self.settings.effective(bundle.as_deref());
        if scroll != self.scroll_settings {
            self.scroll.configure(scroll.clone());
            self.scroll_settings = scroll;
        }
        if buttons != self.remaps {
            self.buttons.set_remaps(buttons.clone());
            self.remaps = buttons;
        }
        if enabled != self.active {
            self.active = enabled;
            if !enabled {
                self.reset();
            }
        }
    }

    /// Drops all in-flight state (tap disabled by the system, app switched to "disabled",
    /// shutdown) and gives the pointer back.
    pub fn reset(&mut self) {
        self.scroll.reset();
        self.buttons.reset();
        self.momentum = None;
        self.drag = None;
        self.swallowed.clear();
        self.carry.clear();
        system::set_pointer_frozen(false);
    }

    // ------------------------------------------------------------------ capture

    pub fn begin_capture(&mut self, tx: SyncSender<CapturedButton>) -> Result<(), String> {
        if self.capture.is_some() {
            return Err("another button capture is already in progress".into());
        }
        self.capture = Some(tx);
        Ok(())
    }

    pub fn end_capture(&mut self) {
        self.capture = None;
    }

    // ------------------------------------------------------------------- events

    pub fn on_flags(&mut self, flags: u64) {
        self.flags = flags;
    }

    pub fn on_button(&mut self, button: Button, down: bool, flags: u64, now: Duration) -> Outcome {
        self.flags = flags;
        if down {
            if let Some(tx) = self.capture.take() {
                let modifiers = modifiers_from_flags(flags);
                // The receiver may have timed out in the same instant; the press is still ours.
                let _ = tx.try_send(CapturedButton { button, modifiers });
                self.captured_down.insert(button);
                return Outcome {
                    drop: true,
                    cmds: Vec::new(),
                };
            }
        } else if self.captured_down.remove(&button) {
            return Outcome {
                drop: true,
                cmds: Vec::new(),
            };
        }
        self.sync_app();
        if !self.active {
            return Outcome::pass();
        }
        let (verdict, effects) = self.buttons.button(ButtonEvent {
            button,
            down,
            modifiers: modifiers_from_flags(flags),
            now,
        });
        if down && verdict == Verdict::Swallow {
            self.swallowed.insert(button);
        } else if !down {
            self.swallowed.remove(&button);
        }
        let mut cmds = Vec::new();
        self.run_effects(effects, now, &mut cmds);
        Outcome {
            drop: verdict == Verdict::Swallow,
            cmds,
        }
    }

    /// Pointer motion; `dragged` is the button of a `*MouseDragged` event.
    pub fn on_motion(
        &mut self,
        dragged: Option<Button>,
        dx: f64,
        dy: f64,
        flags: u64,
        now: Duration,
    ) -> Outcome {
        self.flags = flags;
        if dragged.is_some_and(|b| self.captured_down.contains(&b)) {
            return Outcome {
                drop: true,
                cmds: Vec::new(),
            };
        }
        self.sync_app();
        if !self.active {
            return Outcome::pass();
        }
        let effects = self.buttons.motion(dx, dy, now);
        let mut cmds = Vec::new();
        self.run_effects(effects, now, &mut cmds);
        let drop = self.buttons.in_drag() || dragged.is_some_and(|b| self.swallowed.contains(&b));
        Outcome { drop, cmds }
    }

    /// A notched wheel event of `dx`/`dy` lines.
    pub fn on_scroll(&mut self, dx: f64, dy: f64, flags: u64, now: Duration) -> Outcome {
        self.flags = flags;
        self.sync_app();
        if !self.active {
            return Outcome::pass();
        }
        let held_by_button = self.buttons.scroll_mode_held();
        let mode =
            held_by_button.or_else(|| self.scroll_settings.mode_for(&modifiers_from_flags(flags)));
        let s = &self.scroll_settings;
        if s.smoothness == Smoothness::Off && !s.reverse_direction && mode.is_none() {
            return Outcome::pass();
        }
        self.scroll_flags_clear = match (held_by_button, mode) {
            (None, Some(mode)) => modifier_of(s, mode).map_or(0, flag_bits),
            _ => 0,
        };
        // A wheel tick takes over from a running drag fling.
        let mut cmds = Vec::new();
        if let Some(end) = self.end_momentum() {
            cmds.push(end);
        }
        let frames = self.scroll.wheel(Wheel { dx, dy, mode }, now);
        self.push_frames(frames, &mut cmds);
        Outcome { drop: true, cmds }
    }

    // --------------------------------------------------------------------- timer

    pub fn tick(&mut self, now: Duration) -> Vec<Cmd> {
        let mut cmds = Vec::new();
        if self.scroll.is_active() {
            let frames = self.scroll.tick(now);
            self.push_frames(frames, &mut cmds);
        }
        if let Some(frame) = self.momentum.as_mut().and_then(|m| m.step(now)) {
            cmds.extend(self.frame_cmd(frame, true, 0));
        }
        if self.momentum.as_ref().is_some_and(Momentum::is_done) {
            self.momentum = None;
        }
        let effects = self.buttons.tick(now);
        self.run_effects(effects, now, &mut cmds);
        cmds
    }

    /// When [`tick`](Self::tick) must run next, in the caller's time base.
    pub fn next_wake(&self, now: Duration) -> Option<Duration> {
        let animating = self.scroll.is_active() || self.momentum.is_some();
        let frame = animating.then_some(now + FRAME_INTERVAL);
        match (frame, self.buttons.next_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    // ------------------------------------------------------------------ effects

    fn run_effects(&mut self, effects: Vec<Effect>, now: Duration, cmds: &mut Vec<Cmd>) {
        for effect in effects {
            match effect {
                Effect::Run(action) => match action {
                    Action::Button { button } => cmds.push(Cmd::Click(button)),
                    Action::Key { shortcut } => cmds.push(Cmd::Shortcut(shortcut)),
                    Action::System { action } => cmds.push(Cmd::System(action)),
                    Action::Disabled | Action::Drag { .. } | Action::ScrollMode { .. } => {}
                },
                Effect::ReplayClick { button } => cmds.push(Cmd::Click(button)),
                Effect::ButtonDown { button } => cmds.push(Cmd::ButtonDown(button)),
                Effect::ButtonUp { button } => cmds.push(Cmd::ButtonUp(button)),
                // The engine keeps the held mode; `on_scroll` asks it.
                Effect::HoldStart { .. } | Effect::HoldEnd { .. } => {}
                Effect::DragStart { .. } => self.start_drag(cmds),
                Effect::DragMove { gesture, dx, dy } => self.drag_move(gesture, dx, dy, now, cmds),
                Effect::DragEnd { gesture } => self.end_drag(gesture, now, cmds),
            }
        }
    }

    fn start_drag(&mut self, cmds: &mut Vec<Cmd>) {
        cmds.extend(self.end_momentum());
        self.scroll.reset();
        system::set_pointer_frozen(true);
        self.drag = Some(Drag {
            swipe: Swipe::default(),
            velocity: Velocity::default(),
            began: false,
            sign: if system::natural_scrolling() {
                1.0
            } else {
                -1.0
            },
        });
    }

    fn drag_move(
        &mut self,
        gesture: DragGesture,
        dx: f64,
        dy: f64,
        now: Duration,
        cmds: &mut Vec<Cmd>,
    ) {
        let Some(drag) = &mut self.drag else { return };
        if gesture != DragGesture::ScrollAndNavigate {
            if let Some(action) = drag.swipe.add(gesture, dx, dy) {
                cmds.push(Cmd::System(action));
            }
            return;
        }
        drag.velocity.add(now, dx, dy);
        let phase = if drag.began {
            Phase::Changed
        } else {
            drag.began = true;
            Phase::Began
        };
        let frame = Frame {
            dx: dx * drag.sign,
            dy: dy * drag.sign,
            phase,
            zoom: false,
        };
        cmds.extend(self.frame_cmd(frame, true, 0));
    }

    fn end_drag(&mut self, gesture: DragGesture, now: Duration, cmds: &mut Vec<Cmd>) {
        system::set_pointer_frozen(false);
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        if gesture != DragGesture::ScrollAndNavigate || !drag.began {
            return;
        }
        let end = Frame {
            dx: 0.0,
            dy: 0.0,
            phase: Phase::Ended,
            zoom: false,
        };
        cmds.extend(self.frame_cmd(end, true, 0));
        let (vx, vy) = drag.velocity.at(now);
        self.momentum = Momentum::start(vx * drag.sign, vy * drag.sign, now);
    }

    /// Stops a running fling, telling apps it ended.
    fn end_momentum(&mut self) -> Option<Cmd> {
        self.momentum.take()?;
        let end = Frame {
            dx: 0.0,
            dy: 0.0,
            phase: Phase::MomentumEnded,
            zoom: false,
        };
        self.frame_cmd(end, true, 0)
    }

    // ------------------------------------------------------------------- frames

    fn push_frames(&mut self, frames: Vec<Frame>, cmds: &mut Vec<Cmd>) {
        let s = &self.scroll_settings;
        let phased = s.trackpad_simulation && s.smoothness != Smoothness::Off;
        let clear = self.scroll_flags_clear;
        for frame in frames {
            cmds.extend(self.frame_cmd(frame, phased && !frame.zoom, clear));
        }
    }

    /// Converts a frame to a post command; `None` when it would move nothing.
    fn frame_cmd(&mut self, frame: Frame, phased: bool, flags_clear: u64) -> Option<Cmd> {
        let (dx, dy) = if frame.zoom {
            // Zoom amounts back to wheel pixels: apps zoom on Cmd+scroll.
            (0.0, frame.dy * PX_PER_LINE / ZOOM_PER_LINE)
        } else {
            (frame.dx, frame.dy)
        };
        if frame.phase == Phase::Began {
            self.carry.clear();
        }
        let (px, py) = self.carry.take(dx, dy);
        let phase = phased.then_some(frame.phase);
        let boundary = phase.is_some_and(post::is_boundary);
        if px == 0 && py == 0 && !boundary {
            return None;
        }
        let (flags_clear, flags_set) = if frame.zoom {
            (MODIFIER_MASK, COMMAND)
        } else {
            (flags_clear, 0)
        };
        Some(Cmd::Scroll(ScrollPost {
            dx: px,
            dy: py,
            phase,
            flags_clear,
            flags_set,
        }))
    }
}
