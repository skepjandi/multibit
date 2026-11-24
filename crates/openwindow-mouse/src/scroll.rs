//! Smooth-scroll engine: turns notched wheel ticks into eased pixel frames.
//!
//! Pure: the caller passes a monotonic `Duration` and posts the returned frames. Each wheel
//! tick adds a target distance; `tick` moves a fixed fraction of the remaining distance per
//! unit time (`1 - exp(-dt/tau)`), which is frame-rate independent and sums exactly to the
//! requested distance. With trackpad simulation the same motion is labelled as gesture phases:
//! `Began`/`Changed` while the wheel is being turned, `Ended` once it stopped for
//! [`LIFT_AFTER`], then the rest of the distance plays out as momentum.

use std::time::Duration;

use crate::model::{ScrollMode, ScrollSettings, ScrollSpeed, Smoothness};

/// Pixels one wheel line scrolls.
pub const PX_PER_LINE: f64 = 40.0;
/// Magnification delta one wheel line zooms.
pub const ZOOM_PER_LINE: f64 = 0.05;
/// Distance multiplier of [`ScrollMode::Quick`].
pub const QUICK_FACTOR: f64 = 4.0;
/// Distance multiplier of [`ScrollMode::Precise`].
pub const PRECISE_FACTOR: f64 = 0.25;
/// Wheel idle time after which the simulated fingers lift off.
pub const LIFT_AFTER: Duration = Duration::from_millis(100);
/// Ticks closer together than this build up acceleration.
pub const ACCEL_WINDOW: Duration = Duration::from_millis(150);
/// Remaining distance below which the animation snaps to its end.
const SNAP_PX: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Began,
    Changed,
    Ended,
    MomentumBegan,
    Momentum,
    MomentumEnded,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    /// Wheel lines, sign as delivered by the OS.
    pub dx: f64,
    pub dy: f64,
    pub mode: Option<ScrollMode>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Pixels to post (or the zoom amount in `dy` when `zoom`).
    pub dx: f64,
    pub dy: f64,
    pub phase: Phase,
    pub zoom: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    /// Fingers down; `first` until the `Began` frame went out.
    Finger {
        first: bool,
    },
    Momentum {
        began: bool,
    },
}

#[derive(Debug)]
pub struct ScrollEngine {
    settings: ScrollSettings,
    state: State,
    remaining: (f64, f64),
    last_tick: Duration,
    last_input: Option<Duration>,
    streak: u32,
    /// Sign of the last tick's dominant axis, to restart acceleration on reversal.
    last_sign: (i8, i8),
}

fn sign(v: f64) -> i8 {
    if v > 0.0 {
        1
    } else if v < 0.0 {
        -1
    } else {
        0
    }
}

fn frame(dx: f64, dy: f64, phase: Phase) -> Frame {
    Frame {
        dx,
        dy,
        phase,
        zoom: false,
    }
}

impl ScrollEngine {
    pub fn new(settings: ScrollSettings) -> Self {
        Self {
            settings,
            state: State::Idle,
            remaining: (0.0, 0.0),
            last_tick: Duration::ZERO,
            last_input: None,
            streak: 0,
            last_sign: (0, 0),
        }
    }

    /// Applies new settings immediately; running motion keeps its remaining distance.
    pub fn configure(&mut self, settings: ScrollSettings) {
        self.settings = settings;
    }

    pub fn is_active(&self) -> bool {
        self.state != State::Idle || self.remaining != (0.0, 0.0)
    }

    /// Drops all pending motion without emitting frames.
    pub fn reset(&mut self) {
        self.state = State::Idle;
        self.remaining = (0.0, 0.0);
        self.streak = 0;
        self.last_sign = (0, 0);
        self.last_input = None;
    }

    fn tau(&self) -> f64 {
        match self.settings.smoothness {
            Smoothness::High => 0.25,
            _ => 0.12,
        }
    }

    fn speed_factor(&self) -> f64 {
        match self.settings.speed {
            ScrollSpeed::Low => 0.6,
            ScrollSpeed::Medium => 1.0,
            ScrollSpeed::High => 1.6,
        }
    }

    /// Feeds one wheel event; returns the frames to post right now.
    pub fn wheel(&mut self, wheel: Wheel, now: Duration) -> Vec<Frame> {
        let flip = if self.settings.reverse_direction {
            -1.0
        } else {
            1.0
        };
        if wheel.mode == Some(ScrollMode::Zoom) {
            let dy = (wheel.dy + wheel.dx) * ZOOM_PER_LINE * flip;
            return vec![Frame {
                dx: 0.0,
                dy,
                phase: Phase::Changed,
                zoom: true,
            }];
        }
        let (mut dx, mut dy) = (wheel.dx, wheel.dy);
        if wheel.mode == Some(ScrollMode::Horizontal) {
            dx += dy;
            dy = 0.0;
        }
        let mode_factor = match wheel.mode {
            Some(ScrollMode::Quick) => QUICK_FACTOR,
            Some(ScrollMode::Precise) => PRECISE_FACTOR,
            _ => 1.0,
        };
        let base = PX_PER_LINE * mode_factor * flip;

        if self.settings.smoothness == Smoothness::Off {
            return vec![frame(dx * base, dy * base, Phase::Changed)];
        }

        let mut out = Vec::new();
        if matches!(self.state, State::Momentum { .. }) {
            out.push(frame(0.0, 0.0, Phase::MomentumEnded));
            self.state = State::Idle;
        }
        if !self.is_active() {
            self.last_tick = now;
        }

        let signs = (sign(dx), sign(dy));
        let reversed = (signs.0 != 0 && signs.0 == -self.last_sign.0)
            || (signs.1 != 0 && signs.1 == -self.last_sign.1);
        let quick = self
            .last_input
            .is_some_and(|t| now.saturating_sub(t) < ACCEL_WINDOW);
        if reversed || !quick {
            self.streak = 0;
        } else {
            self.streak = (self.streak + 1).min(10);
        }
        if signs != (0, 0) {
            self.last_sign = signs;
        }
        self.last_input = Some(now);

        let accel = if wheel.mode == Some(ScrollMode::Precise) {
            1.0
        } else {
            1.0 + 0.2 * f64::from(self.streak)
        };
        let scale = base * self.speed_factor() * accel;
        let add = (dx * scale, dy * scale);
        // Brake: new input against the running motion cancels it instead of fighting it.
        if sign(add.0) == -sign(self.remaining.0) {
            self.remaining.0 = 0.0;
        }
        if sign(add.1) == -sign(self.remaining.1) {
            self.remaining.1 = 0.0;
        }
        self.remaining.0 += add.0;
        self.remaining.1 += add.1;

        if self.settings.trackpad_simulation && self.state == State::Idle {
            self.state = State::Finger { first: true };
        }
        out
    }

    /// Advances the animation to `now`; call every few ms while [`is_active`](Self::is_active).
    pub fn tick(&mut self, now: Duration) -> Vec<Frame> {
        let dt = now.saturating_sub(self.last_tick).as_secs_f64();
        self.last_tick = now;
        let mut out = Vec::new();

        if !self.settings.trackpad_simulation {
            // Close a gesture the previous settings left open.
            match self.state {
                State::Finger { first: false } => out.push(frame(0.0, 0.0, Phase::Ended)),
                State::Momentum { began: true } => {
                    out.push(frame(0.0, 0.0, Phase::MomentumEnded));
                }
                _ => {}
            }
            self.state = State::Idle;
        } else if self.state == State::Idle && self.remaining != (0.0, 0.0) {
            self.state = State::Finger { first: true };
        }

        if self.remaining == (0.0, 0.0) && self.state == State::Idle {
            return out;
        }
        let (dx, dy) = self.step(dt);

        match self.state {
            State::Idle => {
                if dx != 0.0 || dy != 0.0 {
                    out.push(frame(dx, dy, Phase::Changed));
                }
            }
            State::Finger { first } => {
                let lifted = self
                    .last_input
                    .map_or(true, |t| now.saturating_sub(t) >= LIFT_AFTER);
                if first {
                    out.push(frame(dx, dy, Phase::Began));
                    if lifted {
                        out.push(frame(0.0, 0.0, Phase::Ended));
                    }
                } else if lifted {
                    out.push(frame(dx, dy, Phase::Ended));
                } else if dx != 0.0 || dy != 0.0 {
                    out.push(frame(dx, dy, Phase::Changed));
                }
                self.state = if !lifted {
                    State::Finger { first: false }
                } else if self.remaining == (0.0, 0.0) {
                    State::Idle
                } else {
                    State::Momentum { began: false }
                };
            }
            State::Momentum { began } => {
                if self.remaining == (0.0, 0.0) {
                    out.push(frame(dx, dy, Phase::MomentumEnded));
                    self.state = State::Idle;
                } else if began {
                    out.push(frame(dx, dy, Phase::Momentum));
                } else {
                    out.push(frame(dx, dy, Phase::MomentumBegan));
                    self.state = State::Momentum { began: true };
                }
            }
        }
        out
    }

    /// Moves the eased fraction of the remaining distance and returns it.
    fn step(&mut self, dt: f64) -> (f64, f64) {
        let k = 1.0 - (-dt / self.tau()).exp();
        let axis = |rem: &mut f64| {
            let mut moved = *rem * k;
            *rem -= moved;
            if rem.abs() < SNAP_PX {
                moved += *rem;
                *rem = 0.0;
            }
            moved
        };
        let dx = axis(&mut self.remaining.0);
        let dy = axis(&mut self.remaining.1);
        (dx, dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn settings(smooth: Smoothness, sim: bool) -> ScrollSettings {
        ScrollSettings {
            smoothness: smooth,
            trackpad_simulation: sim,
            speed: ScrollSpeed::Medium,
            reverse_direction: false,
            ..ScrollSettings::default()
        }
    }

    fn wheel(dx: f64, dy: f64) -> Wheel {
        Wheel { dx, dy, mode: None }
    }

    /// Runs one wheel tick at t=0 then ticks every `step` ms until inactive.
    fn run(engine: &mut ScrollEngine, w: Wheel, step: u64) -> Vec<Frame> {
        let mut frames = engine.wheel(w, ms(0));
        let mut t = 0;
        while engine.is_active() {
            t += step;
            frames.extend(engine.tick(ms(t)));
            assert!(t < 20_000, "animation never ended");
        }
        frames
    }

    fn total(frames: &[Frame]) -> (f64, f64) {
        frames
            .iter()
            .fold((0.0, 0.0), |a, f| (a.0 + f.dx, a.1 + f.dy))
    }

    #[test]
    fn converges_to_requested_distance() {
        for sim in [false, true] {
            for smooth in [Smoothness::Regular, Smoothness::High] {
                let mut e = ScrollEngine::new(settings(smooth, sim));
                let frames = run(&mut e, wheel(0.0, 3.0), 8);
                let (x, y) = total(&frames);
                assert!((y - 3.0 * PX_PER_LINE).abs() < 1.0, "{y}");
                assert_eq!(x, 0.0);
            }
        }
    }

    #[test]
    fn frame_rate_independent() {
        let mut a = ScrollEngine::new(settings(Smoothness::Regular, false));
        let mut b = ScrollEngine::new(settings(Smoothness::Regular, false));
        let fa = run(&mut a, wheel(0.0, 5.0), 8);
        let fb = run(&mut b, wheel(0.0, 5.0), 16);
        assert!((total(&fa).1 - total(&fb).1).abs() < 1.0);
        // Same position at the same instant (t = 96 ms is a multiple of both steps).
        let mut a = ScrollEngine::new(settings(Smoothness::Regular, false));
        let mut b = ScrollEngine::new(settings(Smoothness::Regular, false));
        a.wheel(wheel(0.0, 5.0), ms(0));
        b.wheel(wheel(0.0, 5.0), ms(0));
        let sa: f64 = (1..=12).flat_map(|i| a.tick(ms(i * 8))).map(|f| f.dy).sum();
        let sb: f64 = (1..=6).flat_map(|i| b.tick(ms(i * 16))).map(|f| f.dy).sum();
        assert!((sa - sb).abs() < 1e-6, "{sa} vs {sb}");
    }

    #[test]
    fn high_is_glidier_than_regular() {
        let at = |smooth| {
            let mut e = ScrollEngine::new(settings(smooth, false));
            e.wheel(wheel(0.0, 3.0), ms(0));
            (1..=6)
                .flat_map(|i| e.tick(ms(i * 16)))
                .map(|f| f.dy)
                .sum::<f64>()
        };
        assert!(at(Smoothness::Regular) > at(Smoothness::High));
    }

    #[test]
    fn speed_scales_distance() {
        let dist = |speed| {
            let mut s = settings(Smoothness::Regular, false);
            s.speed = speed;
            total(&run(&mut ScrollEngine::new(s), wheel(0.0, 1.0), 8)).1
        };
        assert!(dist(ScrollSpeed::Low) < dist(ScrollSpeed::Medium));
        assert!(dist(ScrollSpeed::Medium) < dist(ScrollSpeed::High));
    }

    #[test]
    fn reverse_flips_both_axes() {
        let mut s = settings(Smoothness::Regular, false);
        s.reverse_direction = true;
        let mut e = ScrollEngine::new(s);
        let (x, y) = total(&run(&mut e, wheel(2.0, 3.0), 8));
        assert!((x + 2.0 * PX_PER_LINE).abs() < 1.0);
        assert!((y + 3.0 * PX_PER_LINE).abs() < 1.0);
    }

    #[test]
    fn horizontal_mode_moves_dy_into_dx() {
        let mut e = ScrollEngine::new(settings(Smoothness::Regular, false));
        let w = Wheel {
            mode: Some(ScrollMode::Horizontal),
            ..wheel(0.0, 2.0)
        };
        let (x, y) = total(&run(&mut e, w, 8));
        assert!((x - 2.0 * PX_PER_LINE).abs() < 1.0);
        assert_eq!(y, 0.0);
    }

    #[test]
    fn quick_and_precise_ratios() {
        let dist = |mode| {
            let mut e = ScrollEngine::new(settings(Smoothness::Regular, false));
            let w = Wheel {
                mode,
                ..wheel(0.0, 2.0)
            };
            total(&run(&mut e, w, 8)).1
        };
        let normal = dist(None);
        assert!((dist(Some(ScrollMode::Quick)) / normal - QUICK_FACTOR).abs() < 0.05);
        assert!((dist(Some(ScrollMode::Precise)) / normal - PRECISE_FACTOR).abs() < 0.05);
    }

    #[test]
    fn zoom_emits_zoom_frames_with_dy_only() {
        let mut e = ScrollEngine::new(settings(Smoothness::Regular, true));
        let w = Wheel {
            mode: Some(ScrollMode::Zoom),
            ..wheel(0.0, 2.0)
        };
        let frames = e.wheel(w, ms(0));
        assert_eq!(frames.len(), 1);
        assert!(frames[0].zoom);
        assert_eq!(frames[0].dx, 0.0);
        assert!((frames[0].dy - 2.0 * ZOOM_PER_LINE).abs() < 1e-9);
        assert!(!e.is_active());
    }

    #[test]
    fn off_passes_each_tick_through_immediately() {
        let mut e = ScrollEngine::new(settings(Smoothness::Off, true));
        let f = e.wheel(wheel(0.0, -2.0), ms(0));
        assert_eq!(f, vec![frame(0.0, -2.0 * PX_PER_LINE, Phase::Changed)]);
        assert!(!e.is_active());
        assert!(e.tick(ms(8)).is_empty());
    }

    #[test]
    fn phases_are_ordered_and_end_with_momentum_ended() {
        let mut e = ScrollEngine::new(settings(Smoothness::Regular, true));
        let frames = run(&mut e, wheel(0.0, 10.0), 8);
        let phases: Vec<Phase> = frames.iter().map(|f| f.phase).collect();
        assert_eq!(phases.first(), Some(&Phase::Began));
        assert_eq!(phases.last(), Some(&Phase::MomentumEnded));
        let rank = |p: &Phase| match p {
            Phase::Began => 0,
            Phase::Changed => 1,
            Phase::Ended => 2,
            Phase::MomentumBegan => 3,
            Phase::Momentum => 4,
            Phase::MomentumEnded => 5,
        };
        assert!(phases.windows(2).all(|w| rank(&w[0]) <= rank(&w[1])));
        for p in [
            Phase::Began,
            Phase::Ended,
            Phase::MomentumBegan,
            Phase::MomentumEnded,
        ] {
            assert_eq!(phases.iter().filter(|x| **x == p).count(), 1, "{p:?}");
        }
        assert!(e.tick(ms(100_000)).is_empty());
        assert!(!e.is_active());
    }

    #[test]
    fn without_simulation_only_changed_frames() {
        let mut e = ScrollEngine::new(settings(Smoothness::Regular, false));
        let frames = run(&mut e, wheel(0.0, 4.0), 8);
        assert!(frames.iter().all(|f| f.phase == Phase::Changed));
    }

    #[test]
    fn wheel_during_momentum_ends_it_first() {
        let mut e = ScrollEngine::new(settings(Smoothness::High, true));
        e.wheel(wheel(0.0, 10.0), ms(0));
        let mut t = 0;
        let mut saw_momentum = false;
        while !saw_momentum {
            t += 8;
            saw_momentum = e
                .tick(ms(t))
                .iter()
                .any(|f| f.phase == Phase::MomentumBegan);
        }
        let frames = e.wheel(wheel(0.0, 1.0), ms(t + 8));
        assert_eq!(frames, vec![frame(0.0, 0.0, Phase::MomentumEnded)]);
        let next = e.tick(ms(t + 16));
        assert_eq!(next[0].phase, Phase::Began);
    }

    #[test]
    fn direction_reversal_brakes() {
        let mut e = ScrollEngine::new(settings(Smoothness::High, false));
        e.wheel(wheel(0.0, 10.0), ms(0));
        e.tick(ms(8));
        e.wheel(wheel(0.0, -1.0), ms(16));
        let frames = run_from(&mut e, 16);
        let (_, y) = total(&frames);
        // Only the reverse tick remains; the old 10-line target is gone.
        assert!(y < 0.0 && y > -2.0 * PX_PER_LINE, "{y}");
    }

    fn run_from(e: &mut ScrollEngine, start: u64) -> Vec<Frame> {
        let mut t = start;
        let mut frames = Vec::new();
        while e.is_active() {
            t += 8;
            frames.extend(e.tick(ms(t)));
            assert!(t < 20_000);
        }
        frames
    }

    #[test]
    fn rapid_ticks_accelerate() {
        let one = total(&run(
            &mut ScrollEngine::new(settings(Smoothness::Regular, false)),
            wheel(0.0, 1.0),
            8,
        ))
        .1;
        let mut e = ScrollEngine::new(settings(Smoothness::Regular, false));
        for i in 0..5 {
            e.wheel(wheel(0.0, 1.0), ms(i * 20));
        }
        let fast = total(&run_from(&mut e, 80)).1;
        assert!(fast > 5.0 * one);
    }

    #[test]
    fn configure_to_off_finishes_animation_and_closes_gesture() {
        let mut e = ScrollEngine::new(settings(Smoothness::Regular, true));
        e.wheel(wheel(0.0, 5.0), ms(0));
        let mut frames = e.tick(ms(8));
        e.configure(settings(Smoothness::Off, false));
        frames.extend(run_from(&mut e, 8));
        let (_, y) = total(&frames);
        assert!((y - 5.0 * PX_PER_LINE).abs() < 1.0);
        assert!(frames.iter().any(|f| f.phase == Phase::Ended));
    }

    #[test]
    fn reset_drops_motion_silently() {
        let mut e = ScrollEngine::new(settings(Smoothness::Regular, true));
        e.wheel(wheel(0.0, 5.0), ms(0));
        e.tick(ms(8));
        e.reset();
        assert!(!e.is_active());
        assert!(e.tick(ms(16)).is_empty());
    }
}
