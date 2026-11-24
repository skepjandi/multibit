//! Pure drag-gesture helpers: direction picking for the discrete gestures, release-velocity
//! tracking and momentum for the two-finger-swipe emulation.

use crate::model::{DragGesture, SystemAction};
use crate::scroll::{Frame, Phase};
use std::collections::VecDeque;
use std::time::Duration;

/// Pointer distance a drag must cover before a discrete gesture fires.
pub const SWIPE_THRESHOLD: f64 = 60.0;
/// Release velocity is the pointer travel over this trailing window.
const VELOCITY_WINDOW: Duration = Duration::from_millis(80);
/// Slower releases do not fling.
const MIN_FLING_SPEED: f64 = 150.0;
/// Momentum ends below this speed (pixels per second).
const STOP_SPEED: f64 = 30.0;
/// Time constant of the exponential momentum decay.
const MOMENTUM_TAU: f64 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// The dominant direction of the accumulated pointer travel, once it passed `threshold` on
/// that axis. Pointer y grows downwards.
pub fn pick_direction(dx: f64, dy: f64, threshold: f64) -> Option<Direction> {
    let (ax, ay) = (dx.abs(), dy.abs());
    if ax.max(ay) < threshold {
        return None;
    }
    Some(if ax >= ay {
        if dx > 0.0 {
            Direction::Right
        } else {
            Direction::Left
        }
    } else if dy > 0.0 {
        Direction::Down
    } else {
        Direction::Up
    })
}

/// The action a finished discrete drag maps to. Trackpad semantics: dragging right moves
/// "back" to the Space on the left, like swiping three fingers right.
pub fn discrete_action(gesture: DragGesture, dir: Direction) -> Option<SystemAction> {
    match gesture {
        DragGesture::ScrollAndNavigate => None,
        DragGesture::SpacesAndMissionControl => Some(match dir {
            Direction::Right => SystemAction::SpaceLeft,
            Direction::Left => SystemAction::SpaceRight,
            Direction::Up => SystemAction::MissionControl,
            Direction::Down => SystemAction::AppExpose,
        }),
        DragGesture::DesktopAndLaunchpad => Some(match dir {
            Direction::Right | Direction::Up => SystemAction::ShowDesktop,
            Direction::Left | Direction::Down => SystemAction::Launchpad,
        }),
    }
}

/// Accumulates one drag and reports the discrete action at most once.
#[derive(Debug, Default)]
pub struct Swipe {
    dx: f64,
    dy: f64,
    fired: bool,
}

impl Swipe {
    pub fn add(&mut self, gesture: DragGesture, dx: f64, dy: f64) -> Option<SystemAction> {
        if self.fired {
            return None;
        }
        self.dx += dx;
        self.dy += dy;
        let action = pick_direction(self.dx, self.dy, SWIPE_THRESHOLD)
            .and_then(|dir| discrete_action(gesture, dir))?;
        self.fired = true;
        Some(action)
    }
}

/// Pointer velocity over the last [`VELOCITY_WINDOW`].
#[derive(Debug, Default)]
pub struct Velocity {
    samples: VecDeque<(Duration, f64, f64)>,
}

impl Velocity {
    pub fn add(&mut self, now: Duration, dx: f64, dy: f64) {
        self.samples.push_back((now, dx, dy));
        self.drop_old(now);
    }

    fn drop_old(&mut self, now: Duration) {
        while self
            .samples
            .front()
            .is_some_and(|(t, _, _)| now.saturating_sub(*t) > VELOCITY_WINDOW)
        {
            self.samples.pop_front();
        }
    }

    /// Pixels per second as of `now`.
    pub fn at(&mut self, now: Duration) -> (f64, f64) {
        self.drop_old(now);
        let secs = VELOCITY_WINDOW.as_secs_f64();
        let (sx, sy) = self
            .samples
            .iter()
            .fold((0.0, 0.0), |(x, y), (_, dx, dy)| (x + dx, y + dy));
        (sx / secs, sy / secs)
    }
}

/// Exponentially decaying scroll after the drag was released.
#[derive(Debug)]
pub struct Momentum {
    vx: f64,
    vy: f64,
    last: Duration,
    began: bool,
    done: bool,
}

impl Momentum {
    /// `None` when the release was too slow to fling.
    pub fn start(vx: f64, vy: f64, now: Duration) -> Option<Self> {
        (vx.hypot(vy) >= MIN_FLING_SPEED).then_some(Self {
            vx,
            vy,
            last: now,
            began: false,
            done: false,
        })
    }

    pub fn is_done(&self) -> bool {
        self.done
    }

    /// The next frame, `None` once finished or when no time passed.
    pub fn step(&mut self, now: Duration) -> Option<Frame> {
        if self.done {
            return None;
        }
        let dt = now.saturating_sub(self.last).as_secs_f64();
        if dt <= 0.0 {
            return None;
        }
        self.last = now;
        let decay = (-dt / MOMENTUM_TAU).exp();
        self.vx *= decay;
        self.vy *= decay;
        if self.vx.hypot(self.vy) < STOP_SPEED {
            self.done = true;
            return Some(Frame {
                dx: 0.0,
                dy: 0.0,
                phase: Phase::MomentumEnded,
                zoom: false,
            });
        }
        let phase = if self.began {
            Phase::Momentum
        } else {
            self.began = true;
            Phase::MomentumBegan
        };
        Some(Frame {
            dx: self.vx * dt,
            dy: self.vy * dt,
            phase,
            zoom: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn direction_needs_threshold_and_picks_dominant_axis() {
        assert_eq!(pick_direction(30.0, 20.0, 60.0), None);
        assert_eq!(pick_direction(70.0, 20.0, 60.0), Some(Direction::Right));
        assert_eq!(pick_direction(-70.0, 20.0, 60.0), Some(Direction::Left));
        assert_eq!(pick_direction(10.0, -80.0, 60.0), Some(Direction::Up));
        assert_eq!(pick_direction(10.0, 80.0, 60.0), Some(Direction::Down));
    }

    #[test]
    fn spaces_gesture_maps_trackpad_directions() {
        let g = DragGesture::SpacesAndMissionControl;
        assert_eq!(
            discrete_action(g, Direction::Right),
            Some(SystemAction::SpaceLeft)
        );
        assert_eq!(
            discrete_action(g, Direction::Left),
            Some(SystemAction::SpaceRight)
        );
        assert_eq!(
            discrete_action(g, Direction::Up),
            Some(SystemAction::MissionControl)
        );
        assert_eq!(
            discrete_action(g, Direction::Down),
            Some(SystemAction::AppExpose)
        );
    }

    #[test]
    fn desktop_gesture_maps_spread_and_pinch() {
        let g = DragGesture::DesktopAndLaunchpad;
        assert_eq!(
            discrete_action(g, Direction::Right),
            Some(SystemAction::ShowDesktop)
        );
        assert_eq!(
            discrete_action(g, Direction::Up),
            Some(SystemAction::ShowDesktop)
        );
        assert_eq!(
            discrete_action(g, Direction::Left),
            Some(SystemAction::Launchpad)
        );
        assert_eq!(
            discrete_action(g, Direction::Down),
            Some(SystemAction::Launchpad)
        );
        assert_eq!(
            discrete_action(DragGesture::ScrollAndNavigate, Direction::Up),
            None
        );
    }

    #[test]
    fn swipe_fires_once_per_drag() {
        let g = DragGesture::SpacesAndMissionControl;
        let mut swipe = Swipe::default();
        assert_eq!(swipe.add(g, 30.0, 0.0), None);
        assert_eq!(swipe.add(g, 40.0, 0.0), Some(SystemAction::SpaceLeft));
        assert_eq!(swipe.add(g, 100.0, 0.0), None);
    }

    #[test]
    fn swipe_accumulates_small_moves() {
        let g = DragGesture::DesktopAndLaunchpad;
        let mut swipe = Swipe::default();
        let fired = (0..20).find_map(|_| swipe.add(g, 0.0, 5.0));
        assert_eq!(fired, Some(SystemAction::Launchpad));
    }

    #[test]
    fn velocity_uses_trailing_window() {
        let mut v = Velocity::default();
        v.add(ms(0), 100.0, 0.0);
        v.add(ms(100), 8.0, -4.0);
        let (vx, vy) = v.at(ms(100));
        assert!((vx - 100.0).abs() < 1e-9 && (vy + 50.0).abs() < 1e-9);
        assert_eq!(v.at(ms(500)), (0.0, 0.0));
    }

    #[test]
    fn slow_release_does_not_fling() {
        assert!(Momentum::start(10.0, 10.0, ms(0)).is_none());
        assert!(Momentum::start(500.0, 0.0, ms(0)).is_some());
    }

    #[test]
    fn momentum_decays_and_ends() {
        let mut m = Momentum::start(800.0, 0.0, ms(0)).expect("fling");
        let first = m.step(ms(8)).expect("frame");
        assert_eq!(first.phase, Phase::MomentumBegan);
        let second = m.step(ms(16)).expect("frame");
        assert_eq!(second.phase, Phase::Momentum);
        assert!(second.dx > 0.0 && second.dx < first.dx + 1.0);
        let mut t = 16;
        let last = loop {
            t += 8;
            let frame = m.step(ms(t)).expect("frame");
            if frame.phase == Phase::MomentumEnded {
                break frame;
            }
            assert!(t < 10_000, "momentum never ended");
        };
        assert_eq!((last.dx, last.dy), (0.0, 0.0));
        assert!(m.is_done());
        assert!(m.step(ms(t + 8)).is_none());
    }
}
