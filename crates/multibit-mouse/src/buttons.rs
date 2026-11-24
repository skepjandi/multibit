//! Button remapping state machine: clicks (1-3), holds and drags, per button and modifier set.
//!
//! Pure: the caller feeds button/motion/tick events with a monotonic `Duration` and performs
//! the returned [`Effect`]s. A button without any remap for the modifiers held at press time is
//! passed through untouched. Otherwise its press is swallowed and decided later:
//!
//! - release before the hold threshold without a drag is a click; clicks within
//!   [`MULTI_CLICK_WINDOW`] count up. A click count with a higher-count remap waits for the
//!   window to expire; otherwise it fires on release. A count with no click remap replays
//!   [`Effect::ReplayClick`] once per press in the sequence (all at once when it resolves).
//! - held for [`HOLD_THRESHOLD`] fires the hold remap once; the press then never is a click.
//! - pointer travel of [`DRAG_THRESHOLD`] px with a drag remap starts the drag gesture.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::model::{Action, Button, DragGesture, ModKey, Remap, ScrollMode, Trigger};

pub const HOLD_THRESHOLD: Duration = Duration::from_millis(350);
pub const MULTI_CLICK_WINDOW: Duration = Duration::from_millis(300);
pub const DRAG_THRESHOLD: f64 = 7.0;

#[derive(Debug, Clone, PartialEq)]
pub struct ButtonEvent {
    pub button: Button,
    pub down: bool,
    /// Keyboard modifiers held at this event.
    pub modifiers: Vec<ModKey>,
    pub now: Duration,
}

/// What to do with the original event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Swallow,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// One-shot `Disabled`/`Key`/`System` action.
    Run(Action),
    /// A held-back press had no matching remap: post a normal full click.
    ReplayClick {
        button: Button,
    },
    /// Press/release of a `Button` remap target; a click remap emits both back to back, a hold
    /// remap emits down at the threshold and up on release.
    ButtonDown {
        button: Button,
    },
    ButtonUp {
        button: Button,
    },
    HoldStart {
        mode: ScrollMode,
    },
    HoldEnd {
        mode: ScrollMode,
    },
    DragStart {
        gesture: DragGesture,
    },
    /// Pointer delta in pixels since the previous call (the first one carries the travel that
    /// crossed the threshold).
    DragMove {
        gesture: DragGesture,
        dx: f64,
        dy: f64,
    },
    DragEnd {
        gesture: DragGesture,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum PressState {
    /// Undecided: click, hold or drag.
    Pending,
    Holding {
        mode: Option<ScrollMode>,
        target: Option<Button>,
    },
    Dragging(DragGesture),
    /// Swallowed press that `reset` made us forget; only its release is swallowed.
    Orphan,
}

#[derive(Debug)]
struct Press {
    state: PressState,
    down_at: Duration,
    /// Remaps for this button and modifier set, snapshotted at press time.
    candidates: Vec<Remap>,
    /// Presses in the current click sequence, this one included.
    count: u8,
    moved: (f64, f64),
    modifiers: Vec<ModKey>,
}

/// Click sequence waiting for the multi-click window to expire.
#[derive(Debug)]
struct Sequence {
    button: Button,
    modifiers: Vec<ModKey>,
    count: u8,
    expires: Duration,
    candidates: Vec<Remap>,
}

#[derive(Debug, Default)]
pub struct ButtonEngine {
    remaps: Vec<Remap>,
    presses: BTreeMap<Button, Press>,
    /// Buttons whose down went through untouched, so their up does too.
    passed: BTreeSet<Button>,
    sequence: Option<Sequence>,
}

fn normalized(mods: &[ModKey]) -> Vec<ModKey> {
    let mut m = mods.to_vec();
    m.sort();
    m.dedup();
    m
}

fn find(cands: &[Remap], trigger: Trigger) -> Option<&Remap> {
    cands.iter().find(|r| r.trigger == trigger)
}

fn drag_gesture(cands: &[Remap]) -> Option<DragGesture> {
    match find(cands, Trigger::Drag)?.action {
        Action::Drag { gesture } => Some(gesture),
        _ => None,
    }
}

fn has_higher_click(cands: &[Remap], count: u8) -> bool {
    cands
        .iter()
        .any(|r| matches!(r.trigger, Trigger::Click { count: c } if c > count))
}

/// Resolves a finished click sequence of `count` presses.
fn fire_clicks(cands: &[Remap], button: Button, count: u8, out: &mut Vec<Effect>) {
    match find(cands, Trigger::Click { count }) {
        Some(remap) => match &remap.action {
            Action::Button { button } => {
                out.push(Effect::ButtonDown { button: *button });
                out.push(Effect::ButtonUp { button: *button });
            }
            Action::Disabled => {}
            action @ (Action::Key { .. } | Action::System { .. }) => {
                out.push(Effect::Run(action.clone()));
            }
            // Only valid for drag / hold triggers.
            Action::Drag { .. } | Action::ScrollMode { .. } => {}
        },
        None => out.extend((0..count).map(|_| Effect::ReplayClick { button })),
    }
}

impl ButtonEngine {
    pub fn new(remaps: Vec<Remap>) -> Self {
        Self {
            remaps,
            ..Self::default()
        }
    }

    /// Replaces the remaps; presses already in flight keep the ones they started with.
    pub fn set_remaps(&mut self, remaps: Vec<Remap>) {
        self.remaps = remaps;
    }

    /// Forgets all state without effects. Swallowed buttons still have their release swallowed
    /// and passed ones passed, so down/up pairs stay consistent for the application.
    pub fn reset(&mut self) {
        for press in self.presses.values_mut() {
            press.state = PressState::Orphan;
        }
        self.sequence = None;
    }

    pub fn in_drag(&self) -> bool {
        self.presses
            .values()
            .any(|p| matches!(p.state, PressState::Dragging(_)))
    }

    pub fn scroll_mode_held(&self) -> Option<ScrollMode> {
        self.presses.values().find_map(|p| match p.state {
            PressState::Holding { mode, .. } => mode,
            _ => None,
        })
    }

    /// When [`tick`](Self::tick) must run next.
    pub fn next_deadline(&self) -> Option<Duration> {
        let holds = self
            .presses
            .values()
            .filter(|p| p.state == PressState::Pending)
            .filter(|p| find(&p.candidates, Trigger::Hold).is_some())
            .map(|p| p.down_at + HOLD_THRESHOLD);
        holds.chain(self.sequence.as_ref().map(|s| s.expires)).min()
    }

    pub fn tick(&mut self, now: Duration) -> Vec<Effect> {
        let mut out = Vec::new();
        let buttons: Vec<Button> = self.presses.keys().copied().collect();
        for button in buttons {
            self.promote_hold(button, now, &mut out);
        }
        self.expire_sequence(now, &mut out);
        out
    }

    pub fn motion(&mut self, dx: f64, dy: f64, now: Duration) -> Vec<Effect> {
        let mut out = Vec::new();
        let buttons: Vec<Button> = self.presses.keys().copied().collect();
        for &button in &buttons {
            self.promote_hold(button, now, &mut out);
        }
        for press in self.presses.values() {
            if let PressState::Dragging(gesture) = press.state {
                if dx != 0.0 || dy != 0.0 {
                    out.push(Effect::DragMove { gesture, dx, dy });
                }
                return out;
            }
        }
        for press in self.presses.values_mut() {
            if press.state == PressState::Pending && drag_gesture(&press.candidates).is_some() {
                press.moved.0 += dx;
                press.moved.1 += dy;
            }
        }
        let crossed = buttons.into_iter().find(|b| {
            self.presses.get(b).is_some_and(|p| {
                p.state == PressState::Pending
                    && drag_gesture(&p.candidates).is_some()
                    && p.moved.0.hypot(p.moved.1) >= DRAG_THRESHOLD
            })
        });
        if let Some(button) = crossed {
            self.start_drag(button, &mut out);
        }
        out
    }

    pub fn button(&mut self, ev: ButtonEvent) -> (Verdict, Vec<Effect>) {
        let mut out = Vec::new();
        let verdict = if ev.down {
            self.down(&ev, &mut out)
        } else {
            self.up(&ev, &mut out)
        };
        (verdict, out)
    }

    fn down(&mut self, ev: &ButtonEvent, out: &mut Vec<Effect>) -> Verdict {
        let button = ev.button;
        if self.presses.contains_key(&button) {
            return Verdict::Swallow;
        }
        if self.passed.contains(&button) {
            return Verdict::Pass;
        }
        let mods = normalized(&ev.modifiers);

        let continues = self
            .sequence
            .as_ref()
            .is_some_and(|s| s.button == button && s.modifiers == mods && ev.now < s.expires);
        let (count, candidates) = if continues {
            match self.sequence.take() {
                Some(s) => (s.count + 1, s.candidates),
                None => (1, Vec::new()),
            }
        } else {
            // A different button/modifier press or an expired window settles the old sequence.
            self.expire_sequence(ev.now, out);
            if let Some(s) = self.sequence.take() {
                fire_clicks(&s.candidates, s.button, s.count, out);
            }
            let cands: Vec<Remap> = self
                .remaps
                .iter()
                .filter(|r| r.button == button && normalized(&r.modifiers) == mods)
                .cloned()
                .collect();
            (1, cands)
        };

        if candidates.is_empty() {
            self.passed.insert(button);
            return Verdict::Pass;
        }
        self.presses.insert(
            button,
            Press {
                state: PressState::Pending,
                down_at: ev.now,
                candidates,
                count,
                moved: (0.0, 0.0),
                modifiers: mods,
            },
        );
        Verdict::Swallow
    }

    fn up(&mut self, ev: &ButtonEvent, out: &mut Vec<Effect>) -> Verdict {
        let button = ev.button;
        self.promote_hold(button, ev.now, out);
        let Some(press) = self.presses.remove(&button) else {
            self.passed.remove(&button);
            return Verdict::Pass;
        };
        match press.state {
            PressState::Orphan => {}
            PressState::Dragging(gesture) => out.push(Effect::DragEnd { gesture }),
            PressState::Holding { mode, target } => {
                if let Some(mode) = mode {
                    out.push(Effect::HoldEnd { mode });
                }
                if let Some(button) = target {
                    out.push(Effect::ButtonUp { button });
                }
            }
            PressState::Pending => self.released_click(button, press, ev, out),
        }
        Verdict::Swallow
    }

    fn released_click(
        &mut self,
        button: Button,
        press: Press,
        ev: &ButtonEvent,
        out: &mut Vec<Effect>,
    ) {
        if has_higher_click(&press.candidates, press.count) {
            self.sequence = Some(Sequence {
                button,
                modifiers: press.modifiers,
                count: press.count,
                expires: ev.now + MULTI_CLICK_WINDOW,
                candidates: press.candidates,
            });
        } else {
            fire_clicks(&press.candidates, button, press.count, out);
        }
    }

    fn expire_sequence(&mut self, now: Duration, out: &mut Vec<Effect>) {
        if self.sequence.as_ref().is_some_and(|s| now >= s.expires) {
            if let Some(s) = self.sequence.take() {
                fire_clicks(&s.candidates, s.button, s.count, out);
            }
        }
    }

    /// Settles clicks that preceded this press in its sequence; a hold or drag is a new gesture.
    fn flush_prior_clicks(press: &mut Press, button: Button, out: &mut Vec<Effect>) {
        if press.count > 1 {
            fire_clicks(&press.candidates, button, press.count - 1, out);
            press.count = 1;
        }
    }

    fn promote_hold(&mut self, button: Button, now: Duration, out: &mut Vec<Effect>) {
        let Some(press) = self.presses.get_mut(&button) else {
            return;
        };
        if press.state != PressState::Pending || now < press.down_at + HOLD_THRESHOLD {
            return;
        }
        let Some(action) = find(&press.candidates, Trigger::Hold).map(|r| r.action.clone()) else {
            return;
        };
        Self::flush_prior_clicks(press, button, out);
        let (mode, target) = match &action {
            Action::ScrollMode { mode } => {
                out.push(Effect::HoldStart { mode: *mode });
                (Some(*mode), None)
            }
            Action::Button { button } => {
                out.push(Effect::ButtonDown { button: *button });
                (None, Some(*button))
            }
            Action::Key { .. } | Action::System { .. } => {
                out.push(Effect::Run(action));
                (None, None)
            }
            Action::Disabled | Action::Drag { .. } => (None, None),
        };
        press.state = PressState::Holding { mode, target };
    }

    fn start_drag(&mut self, button: Button, out: &mut Vec<Effect>) {
        let Some(press) = self.presses.get_mut(&button) else {
            return;
        };
        let Some(gesture) = drag_gesture(&press.candidates) else {
            return;
        };
        Self::flush_prior_clicks(press, button, out);
        press.state = PressState::Dragging(gesture);
        out.push(Effect::DragStart { gesture });
        out.push(Effect::DragMove {
            gesture,
            dx: press.moved.0,
            dy: press.moved.1,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SystemAction;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn remap(button: Button, trigger: Trigger, action: Action) -> Remap {
        Remap {
            button,
            modifiers: vec![],
            trigger,
            action,
        }
    }

    fn click(count: u8) -> Trigger {
        Trigger::Click { count }
    }

    fn sys(action: SystemAction) -> Action {
        Action::System { action }
    }

    fn ev(button: Button, down: bool, mods: &[ModKey], now: u64) -> ButtonEvent {
        ButtonEvent {
            button,
            down,
            modifiers: mods.to_vec(),
            now: ms(now),
        }
    }

    fn down(e: &mut ButtonEngine, b: Button, now: u64) -> (Verdict, Vec<Effect>) {
        e.button(ev(b, true, &[], now))
    }

    fn up(e: &mut ButtonEngine, b: Button, now: u64) -> (Verdict, Vec<Effect>) {
        e.button(ev(b, false, &[], now))
    }

    const MC: Action = Action::System {
        action: SystemAction::MissionControl,
    };

    #[test]
    fn unmapped_button_passes_untouched() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), MC)]);
        assert_eq!(down(&mut e, 0, 0), (Verdict::Pass, vec![]));
        assert_eq!(up(&mut e, 0, 10), (Verdict::Pass, vec![]));
        assert!(e.tick(ms(1000)).is_empty());
        assert_eq!(e.next_deadline(), None);
    }

    #[test]
    fn single_click_fires_on_release() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), MC)]);
        assert_eq!(down(&mut e, 3, 0), (Verdict::Swallow, vec![]));
        assert_eq!(up(&mut e, 3, 50), (Verdict::Swallow, vec![Effect::Run(MC)]));
    }

    #[test]
    fn button_action_emits_paired_click() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), Action::Button { button: 2 })]);
        down(&mut e, 3, 0);
        assert_eq!(
            up(&mut e, 3, 50).1,
            vec![
                Effect::ButtonDown { button: 2 },
                Effect::ButtonUp { button: 2 }
            ]
        );
    }

    #[test]
    fn disabled_click_is_swallowed_silently() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), Action::Disabled)]);
        down(&mut e, 3, 0);
        assert_eq!(up(&mut e, 3, 50), (Verdict::Swallow, vec![]));
    }

    #[test]
    fn double_click_waits_for_window_when_single_also_mapped() {
        let mut e = ButtonEngine::new(vec![
            remap(3, click(1), sys(SystemAction::Back)),
            remap(3, click(2), MC),
        ]);
        down(&mut e, 3, 0);
        assert!(up(&mut e, 3, 50).1.is_empty());
        assert_eq!(e.next_deadline(), Some(ms(350)));
        assert!(e.tick(ms(349)).is_empty());
        assert_eq!(e.tick(ms(350)), vec![Effect::Run(sys(SystemAction::Back))]);
        assert_eq!(e.next_deadline(), None);
    }

    #[test]
    fn double_click_fires_on_second_release() {
        let mut e = ButtonEngine::new(vec![
            remap(3, click(1), sys(SystemAction::Back)),
            remap(3, click(2), MC),
        ]);
        down(&mut e, 3, 0);
        up(&mut e, 3, 40);
        assert_eq!(down(&mut e, 3, 120), (Verdict::Swallow, vec![]));
        assert_eq!(up(&mut e, 3, 160).1, vec![Effect::Run(MC)]);
        assert!(e.tick(ms(2000)).is_empty());
    }

    #[test]
    fn extremely_fast_double_click_same_instant() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), MC), remap(3, click(2), MC)]);
        down(&mut e, 3, 5);
        up(&mut e, 3, 5);
        down(&mut e, 3, 5);
        assert_eq!(up(&mut e, 3, 5).1, vec![Effect::Run(MC)]);
    }

    #[test]
    fn triple_click_and_expiry_of_second() {
        let mut e = ButtonEngine::new(vec![
            remap(3, click(1), sys(SystemAction::Back)),
            remap(3, click(2), sys(SystemAction::Forward)),
            remap(3, click(3), MC),
        ]);
        for (t, expect) in [(0, 0), (100, 0)] {
            down(&mut e, 3, t);
            assert_eq!(up(&mut e, 3, t + 20).1.len(), expect);
        }
        down(&mut e, 3, 200);
        assert_eq!(up(&mut e, 3, 220).1, vec![Effect::Run(MC)]);

        down(&mut e, 3, 1000);
        up(&mut e, 3, 1020);
        down(&mut e, 3, 1100);
        up(&mut e, 3, 1120);
        assert_eq!(
            e.tick(ms(1420)),
            vec![Effect::Run(sys(SystemAction::Forward))]
        );
    }

    #[test]
    fn late_second_press_starts_new_sequence() {
        let mut e = ButtonEngine::new(vec![
            remap(3, click(1), sys(SystemAction::Back)),
            remap(3, click(2), MC),
        ]);
        down(&mut e, 3, 0);
        up(&mut e, 3, 10);
        let (_, fx) = down(&mut e, 3, 400);
        assert_eq!(fx, vec![Effect::Run(sys(SystemAction::Back))]);
        assert!(up(&mut e, 3, 410).1.is_empty());
    }

    #[test]
    fn click_without_matching_remap_is_replayed() {
        let mut e = ButtonEngine::new(vec![remap(
            2,
            Trigger::Drag,
            Action::Drag {
                gesture: DragGesture::ScrollAndNavigate,
            },
        )]);
        down(&mut e, 2, 0);
        assert_eq!(
            up(&mut e, 2, 30),
            (Verdict::Swallow, vec![Effect::ReplayClick { button: 2 }])
        );
    }

    #[test]
    fn unmatched_count_replays_whole_sequence_on_expiry() {
        let mut e = ButtonEngine::new(vec![remap(3, click(3), MC)]);
        down(&mut e, 3, 0);
        assert!(up(&mut e, 3, 10).1.is_empty());
        down(&mut e, 3, 100);
        assert!(up(&mut e, 3, 110).1.is_empty());
        assert_eq!(
            e.tick(ms(410)),
            vec![
                Effect::ReplayClick { button: 3 },
                Effect::ReplayClick { button: 3 }
            ]
        );
    }

    #[test]
    fn other_button_press_settles_pending_sequence() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), MC), remap(3, click(2), MC)]);
        down(&mut e, 3, 0);
        up(&mut e, 3, 10);
        let (verdict, fx) = down(&mut e, 0, 50);
        assert_eq!(verdict, Verdict::Pass);
        assert_eq!(fx, vec![Effect::Run(MC)]);
    }

    #[test]
    fn hold_fires_once_and_is_not_a_click() {
        let mut e = ButtonEngine::new(vec![
            remap(3, click(1), sys(SystemAction::Back)),
            remap(3, Trigger::Hold, MC),
        ]);
        down(&mut e, 3, 0);
        assert_eq!(e.next_deadline(), Some(ms(350)));
        assert!(e.tick(ms(349)).is_empty());
        assert_eq!(e.tick(ms(350)), vec![Effect::Run(MC)]);
        assert!(e.tick(ms(900)).is_empty());
        assert_eq!(up(&mut e, 3, 1000), (Verdict::Swallow, vec![]));
    }

    #[test]
    fn hold_detected_on_release_without_tick() {
        let mut e = ButtonEngine::new(vec![remap(3, Trigger::Hold, MC)]);
        down(&mut e, 3, 0);
        assert_eq!(up(&mut e, 3, 500).1, vec![Effect::Run(MC)]);
    }

    #[test]
    fn short_press_with_hold_remap_replays_click() {
        let mut e = ButtonEngine::new(vec![remap(3, Trigger::Hold, MC)]);
        down(&mut e, 3, 0);
        assert_eq!(
            up(&mut e, 3, 100).1,
            vec![Effect::ReplayClick { button: 3 }]
        );
    }

    #[test]
    fn hold_scroll_mode_start_and_end() {
        let mut e = ButtonEngine::new(vec![remap(
            3,
            Trigger::Hold,
            Action::ScrollMode {
                mode: ScrollMode::Precise,
            },
        )]);
        assert_eq!(e.scroll_mode_held(), None);
        down(&mut e, 3, 0);
        assert_eq!(
            e.tick(ms(350)),
            vec![Effect::HoldStart {
                mode: ScrollMode::Precise
            }]
        );
        assert_eq!(e.scroll_mode_held(), Some(ScrollMode::Precise));
        assert_eq!(
            up(&mut e, 3, 800).1,
            vec![Effect::HoldEnd {
                mode: ScrollMode::Precise
            }]
        );
        assert_eq!(e.scroll_mode_held(), None);
    }

    #[test]
    fn hold_button_action_pairs_down_and_up() {
        let mut e = ButtonEngine::new(vec![remap(3, Trigger::Hold, Action::Button { button: 2 })]);
        down(&mut e, 3, 0);
        assert_eq!(e.tick(ms(400)), vec![Effect::ButtonDown { button: 2 }]);
        assert_eq!(up(&mut e, 3, 500).1, vec![Effect::ButtonUp { button: 2 }]);
    }

    const GESTURE: DragGesture = DragGesture::SpacesAndMissionControl;

    fn drag_engine() -> ButtonEngine {
        ButtonEngine::new(vec![remap(
            2,
            Trigger::Drag,
            Action::Drag { gesture: GESTURE },
        )])
    }

    #[test]
    fn drag_starts_past_threshold_and_ends_without_click() {
        let mut e = drag_engine();
        down(&mut e, 2, 0);
        assert!(e.motion(3.0, 0.0, ms(10)).is_empty());
        assert!(!e.in_drag());
        assert_eq!(
            e.motion(4.0, 3.0, ms(20)),
            vec![
                Effect::DragStart { gesture: GESTURE },
                Effect::DragMove {
                    gesture: GESTURE,
                    dx: 7.0,
                    dy: 3.0
                }
            ]
        );
        assert!(e.in_drag());
        assert_eq!(
            e.motion(1.0, -2.0, ms(30)),
            vec![Effect::DragMove {
                gesture: GESTURE,
                dx: 1.0,
                dy: -2.0
            }]
        );
        assert_eq!(
            up(&mut e, 2, 40),
            (Verdict::Swallow, vec![Effect::DragEnd { gesture: GESTURE }])
        );
        assert!(!e.in_drag());
    }

    #[test]
    fn motion_without_button_does_nothing() {
        let mut e = drag_engine();
        assert!(e.motion(100.0, 100.0, ms(0)).is_empty());
        down(&mut e, 2, 10);
        assert!(e.motion(2.0, 0.0, ms(20)).is_empty());
    }

    #[test]
    fn motion_without_drag_remap_keeps_click_semantics() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), MC)]);
        down(&mut e, 3, 0);
        assert!(e.motion(500.0, 500.0, ms(10)).is_empty());
        assert_eq!(up(&mut e, 3, 20).1, vec![Effect::Run(MC)]);
    }

    #[test]
    fn drag_cancels_pending_hold() {
        let mut e = ButtonEngine::new(vec![
            remap(2, Trigger::Drag, Action::Drag { gesture: GESTURE }),
            remap(2, Trigger::Hold, MC),
        ]);
        down(&mut e, 2, 0);
        e.motion(20.0, 0.0, ms(100));
        assert!(e.tick(ms(500)).is_empty());
        assert_eq!(
            up(&mut e, 2, 600).1,
            vec![Effect::DragEnd { gesture: GESTURE }]
        );
    }

    #[test]
    fn hold_before_motion_wins_over_drag() {
        let mut e = ButtonEngine::new(vec![
            remap(2, Trigger::Drag, Action::Drag { gesture: GESTURE }),
            remap(2, Trigger::Hold, MC),
        ]);
        down(&mut e, 2, 0);
        assert_eq!(e.motion(20.0, 0.0, ms(400)), vec![Effect::Run(MC)]);
        assert!(!e.in_drag());
    }

    #[test]
    fn modifiers_must_match_at_down() {
        let mut e = ButtonEngine::new(vec![Remap {
            modifiers: vec![ModKey::Shift],
            ..remap(3, click(1), MC)
        }]);
        assert_eq!(e.button(ev(3, true, &[], 0)), (Verdict::Pass, vec![]));
        assert_eq!(e.button(ev(3, false, &[], 5)), (Verdict::Pass, vec![]));
        assert_eq!(
            e.button(ev(3, true, &[ModKey::Shift, ModKey::Alt], 10)).0,
            Verdict::Pass
        );
        e.button(ev(3, false, &[], 15));
        assert_eq!(
            e.button(ev(3, true, &[ModKey::Shift], 20)).0,
            Verdict::Swallow
        );
        // Modifiers released before the button: still the Shift remap.
        assert_eq!(e.button(ev(3, false, &[], 30)).1, vec![Effect::Run(MC)]);
    }

    #[test]
    fn modifier_sequence_continues_with_same_modifiers() {
        let mut e = ButtonEngine::new(vec![
            Remap {
                modifiers: vec![ModKey::Shift],
                ..remap(3, click(1), sys(SystemAction::Back))
            },
            Remap {
                modifiers: vec![ModKey::Shift],
                ..remap(3, click(2), MC)
            },
        ]);
        e.button(ev(3, true, &[ModKey::Shift], 0));
        e.button(ev(3, false, &[ModKey::Shift], 10));
        e.button(ev(3, true, &[ModKey::Shift], 50));
        assert_eq!(
            e.button(ev(3, false, &[ModKey::Shift], 60)).1,
            vec![Effect::Run(MC)]
        );
    }

    #[test]
    fn two_buttons_held_at_once_are_independent() {
        let mut e = ButtonEngine::new(vec![
            remap(3, click(1), sys(SystemAction::Back)),
            remap(4, click(1), sys(SystemAction::Forward)),
        ]);
        down(&mut e, 3, 0);
        down(&mut e, 4, 5);
        assert_eq!(
            up(&mut e, 3, 10).1,
            vec![Effect::Run(sys(SystemAction::Back))]
        );
        assert_eq!(
            up(&mut e, 4, 20).1,
            vec![Effect::Run(sys(SystemAction::Forward))]
        );
    }

    #[test]
    fn passed_button_stays_passed_when_remaps_change_mid_press() {
        let mut e = ButtonEngine::new(vec![]);
        assert_eq!(down(&mut e, 3, 0).0, Verdict::Pass);
        e.set_remaps(vec![remap(3, click(1), MC)]);
        assert_eq!(up(&mut e, 3, 10), (Verdict::Pass, vec![]));
    }

    #[test]
    fn swallowed_press_keeps_its_snapshot_when_remaps_change() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), MC)]);
        down(&mut e, 3, 0);
        e.set_remaps(vec![]);
        assert_eq!(up(&mut e, 3, 10), (Verdict::Swallow, vec![Effect::Run(MC)]));
    }

    #[test]
    fn reset_keeps_down_up_pairs_consistent() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), MC)]);
        down(&mut e, 3, 0);
        down(&mut e, 0, 1);
        e.reset();
        assert_eq!(up(&mut e, 3, 10), (Verdict::Swallow, vec![]));
        assert_eq!(up(&mut e, 0, 11), (Verdict::Pass, vec![]));
        assert_eq!(e.next_deadline(), None);
        assert!(!e.in_drag());
    }

    #[test]
    fn tick_with_nothing_pending_is_empty() {
        let mut e = ButtonEngine::new(vec![remap(3, click(1), MC)]);
        assert_eq!(e.next_deadline(), None);
        assert!(e.tick(ms(10_000)).is_empty());
    }

    #[test]
    fn hold_after_prior_click_flushes_that_click() {
        let mut e = ButtonEngine::new(vec![
            remap(3, click(1), sys(SystemAction::Back)),
            remap(3, click(2), sys(SystemAction::Forward)),
            remap(3, Trigger::Hold, MC),
        ]);
        down(&mut e, 3, 0);
        up(&mut e, 3, 10);
        down(&mut e, 3, 100);
        assert_eq!(
            e.tick(ms(450)),
            vec![Effect::Run(sys(SystemAction::Back)), Effect::Run(MC)]
        );
    }
}
