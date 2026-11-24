//! The running parts: the event tap thread (with retry while the permission is missing), the
//! timer thread that drives animations and button deadlines, and the frontmost-app poller.
//!
//! The tap callback does only cheap engine work under one mutex and posts events itself;
//! macOS disables slow taps, so nothing blocking runs there (process spawns go to short-lived
//! threads, see `actions`).

use super::actions;
use super::apps::Frontmost;
use super::core::{Cmd, Core};
use super::keys;
use super::post::{self, TAG};
use super::system;
use accessibility_sys::AXIsProcessTrusted;
use core_foundation::base::TCFType;
use core_foundation::runloop::{kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFRunLoop};
use core_graphics::event::{
    CGEvent, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
    CallbackResult, EventField,
};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
}

/// How often the threads check whether they were asked to stop.
const STOP_POLL: Duration = Duration::from_millis(100);
/// Pause between attempts to install the tap while the permission is missing.
const RETRY_INTERVAL: Duration = Duration::from_secs(5);
/// How long `Session::start` waits for the first installation attempt.
const START_TIMEOUT: Duration = Duration::from_secs(3);
/// `kCGScrollWheelEventScrollPhase` / `kCGScrollWheelEventMomentumPhase`.
const SCROLL_PHASE: u32 = 99;
const MOMENTUM_PHASE: u32 = 123;

pub const PERMISSION_MESSAGE: &str = "Accessibility permission is required for mouse \
     customization (System Settings > Privacy & Security > Accessibility)";

/// Wakes the timer thread early.
#[derive(Default)]
struct Wake {
    pending: Mutex<bool>,
    signal: Condvar,
}

impl Wake {
    fn notify(&self) {
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.signal.notify_one();
    }

    fn wait(&self, timeout: Duration) {
        let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let (mut pending, _) = self
            .signal
            .wait_timeout_while(pending, timeout, |p| !*p)
            .unwrap_or_else(|e| e.into_inner());
        *pending = false;
    }
}

/// State shared by the tap, the timer thread and the backend facade.
pub struct Shared {
    core: Mutex<Core>,
    pub front: Arc<Frontmost>,
    wake: Wake,
    epoch: Instant,
    pub running: AtomicBool,
    pub error: Mutex<Option<String>>,
    /// Per-app profiles exist, so the frontmost app must be tracked.
    pub track_apps: AtomicBool,
}

impl Shared {
    pub fn new() -> Self {
        let front = Arc::new(Frontmost::default());
        Self {
            core: Mutex::new(Core::new(Arc::clone(&front))),
            front,
            wake: Wake::default(),
            epoch: Instant::now(),
            running: AtomicBool::new(false),
            error: Mutex::new(None),
            track_apps: AtomicBool::new(false),
        }
    }

    pub fn core(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self) -> Duration {
        self.epoch.elapsed()
    }

    pub fn current_error(&self) -> Option<String> {
        self.error.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_error(&self, error: Option<String>) {
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = error;
    }
}

/// The threads of one enabled period; dropping stops and joins them.
pub struct Session {
    stop: Arc<AtomicBool>,
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Session {
    /// Starts the threads and waits for the first tap installation attempt. The session keeps
    /// retrying after a failure, so the error is informational: the caller keeps the session.
    pub fn start(shared: &Arc<Shared>) -> (Session, Result<(), String>) {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let mut threads = Vec::new();
        let mut spawn = |name: &str, job: Box<dyn FnOnce() + Send>| {
            thread::Builder::new()
                .name(format!("openwindow-mouse-{name}"))
                .spawn(job)
                .map(|handle| threads.push(handle))
        };
        let mut errors = Vec::new();
        let (s, st) = (Arc::clone(shared), Arc::clone(&stop));
        errors.extend(spawn("tap", Box::new(move || run_tap(&s, &st, &ready_tx))).err());
        let (s, st) = (Arc::clone(shared), Arc::clone(&stop));
        errors.extend(spawn("timer", Box::new(move || run_timer(&s, &st))).err());
        let (s, st) = (Arc::clone(shared), Arc::clone(&stop));
        errors.extend(spawn("frontmost", Box::new(move || run_frontmost(&s, &st))).err());
        let session = Session {
            stop,
            shared: Arc::clone(shared),
            threads,
        };
        if let Some(err) = errors.first() {
            return (
                session,
                Err(format!("cannot start the mouse threads: {err}")),
            );
        }
        let first = ready_rx
            .recv_timeout(START_TIMEOUT)
            .unwrap_or_else(|_| Err("the event tap did not start in time".into()));
        (session, first)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.shared.wake.notify();
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
        self.shared.running.store(false, Ordering::SeqCst);
        self.shared.front.clear();
        self.shared.core().reset();
    }
}

fn sleep_unless_stopped(stop: &AtomicBool, total: Duration) {
    let mut left = total;
    while !stop.load(Ordering::SeqCst) && !left.is_zero() {
        let slice = left.min(STOP_POLL);
        thread::sleep(slice);
        left -= slice;
    }
}

fn execute(cmds: Vec<Cmd>) {
    for cmd in cmds {
        match cmd {
            Cmd::Scroll(scroll) => post::scroll(&scroll),
            Cmd::Click(button) => post::full_click(button),
            Cmd::ButtonDown(button) => post::click(button, true),
            Cmd::ButtonUp(button) => post::click(button, false),
            Cmd::Shortcut(shortcut) => actions::run_shortcut(&shortcut),
            Cmd::System(action) => actions::run_system(action),
        }
    }
}

// ---------------------------------------------------------------- tap thread

fn run_tap(shared: &Arc<Shared>, stop: &AtomicBool, ready: &mpsc::SyncSender<Result<(), String>>) {
    let mut ready = Some(ready);
    while !stop.load(Ordering::SeqCst) {
        let outcome = run_tap_once(shared, stop, &mut ready);
        shared.running.store(false, Ordering::SeqCst);
        // Whatever the tap held (a frozen pointer, a pending click) must not outlive it.
        shared.core().reset();
        if let Err(message) = outcome {
            shared.set_error(Some(message.clone()));
            if let Some(tx) = ready.take() {
                let _ = tx.send(Err(message));
            }
            sleep_unless_stopped(stop, RETRY_INTERVAL);
        }
    }
    system::set_pointer_frozen(false);
}

const TAP_EVENTS: [CGEventType; 12] = [
    CGEventType::LeftMouseDown,
    CGEventType::LeftMouseUp,
    CGEventType::RightMouseDown,
    CGEventType::RightMouseUp,
    CGEventType::OtherMouseDown,
    CGEventType::OtherMouseUp,
    CGEventType::MouseMoved,
    CGEventType::LeftMouseDragged,
    CGEventType::RightMouseDragged,
    CGEventType::OtherMouseDragged,
    CGEventType::ScrollWheel,
    CGEventType::FlagsChanged,
];

/// Installs the tap and runs the loop until `stop`; `Err` when it could not be installed.
fn run_tap_once(
    shared: &Arc<Shared>,
    stop: &AtomicBool,
    ready: &mut Option<&mpsc::SyncSender<Result<(), String>>>,
) -> Result<(), String> {
    let port = Arc::new(AtomicUsize::new(0));
    let callback_port = Arc::clone(&port);
    let callback_shared = Arc::clone(shared);
    let tap = CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        TAP_EVENTS.to_vec(),
        move |_proxy, kind, event| match kind {
            CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                let port = callback_port.load(Ordering::SeqCst);
                if port != 0 {
                    // SAFETY: `port` is the live tap's mach port; cleared before the tap drops.
                    unsafe { CGEventTapEnable(port as *mut c_void, true) };
                }
                // Half-seen button sequences are meaningless after a gap in the stream.
                callback_shared.core().reset();
                CallbackResult::Keep
            }
            _ => handle_event(&callback_shared, kind, event),
        },
    )
    .map_err(|()| {
        // SAFETY: plain query without arguments.
        if unsafe { AXIsProcessTrusted() } {
            "cannot create the mouse event tap".to_owned()
        } else {
            PERMISSION_MESSAGE.to_owned()
        }
    })?;
    let source = tap
        .mach_port()
        .create_runloop_source(0)
        .map_err(|()| "cannot create the event tap run-loop source".to_owned())?;
    // SAFETY: the run-loop mode constants are CoreFoundation globals.
    let (common, default) = unsafe { (kCFRunLoopCommonModes, kCFRunLoopDefaultMode) };
    CFRunLoop::get_current().add_source(&source, common);
    port.store(
        tap.mach_port().as_concrete_TypeRef() as usize,
        Ordering::SeqCst,
    );
    tap.enable();
    shared.set_error(None);
    shared.running.store(true, Ordering::SeqCst);
    if let Some(tx) = ready.take() {
        let _ = tx.send(Ok(()));
    }
    while !stop.load(Ordering::SeqCst) {
        CFRunLoop::run_in_mode(default, STOP_POLL, false);
    }
    port.store(0, Ordering::SeqCst);
    CFRunLoop::get_current().remove_source(&source, common);
    Ok(())
}

fn integer(event: &CGEvent, field: u32) -> i64 {
    event.get_integer_value_field(field)
}

/// Wheel lines of a notched wheel event as (dx, dy); `None` for trackpad-style (continuous or
/// phased) scrolling and for empty events, which pass through untouched.
fn wheel_lines(event: &CGEvent) -> Option<(f64, f64)> {
    let phased = integer(event, SCROLL_PHASE) != 0 || integer(event, MOMENTUM_PHASE) != 0;
    if phased || integer(event, EventField::SCROLL_WHEEL_EVENT_IS_CONTINUOUS) != 0 {
        return None;
    }
    let fixed = |field| event.get_double_value_field(field);
    let mut dy = fixed(EventField::SCROLL_WHEEL_EVENT_FIXED_POINT_DELTA_AXIS_1);
    let mut dx = fixed(EventField::SCROLL_WHEEL_EVENT_FIXED_POINT_DELTA_AXIS_2);
    if dx == 0.0 && dy == 0.0 {
        dy = integer(event, EventField::SCROLL_WHEEL_EVENT_DELTA_AXIS_1) as f64;
        dx = integer(event, EventField::SCROLL_WHEEL_EVENT_DELTA_AXIS_2) as f64;
    }
    (dx != 0.0 || dy != 0.0).then_some((dx, dy))
}

fn handle_event(shared: &Shared, kind: CGEventType, event: &CGEvent) -> CallbackResult {
    if integer(event, EventField::EVENT_SOURCE_USER_DATA) == TAG {
        return CallbackResult::Keep;
    }
    let flags = event.get_flags().bits();
    let now = shared.now();
    let other = integer(event, EventField::MOUSE_EVENT_BUTTON_NUMBER);
    let outcome = if let CGEventType::FlagsChanged = kind {
        shared.core().on_flags(flags);
        return CallbackResult::Keep;
    } else if let Some((button, down)) = keys::button_of_event(kind, other) {
        let outcome = shared.core().on_button(button, down, flags, now);
        shared.wake.notify();
        outcome
    } else if let CGEventType::ScrollWheel = kind {
        let Some((dx, dy)) = wheel_lines(event) else {
            return CallbackResult::Keep;
        };
        let outcome = shared.core().on_scroll(dx, dy, flags, now);
        shared.wake.notify();
        outcome
    } else {
        let dx = integer(event, EventField::MOUSE_EVENT_DELTA_X) as f64;
        let dy = integer(event, EventField::MOUSE_EVENT_DELTA_Y) as f64;
        let dragged = keys::button_of_drag(kind, other);
        shared.core().on_motion(dragged, dx, dy, flags, now)
    };
    execute(outcome.cmds);
    if outcome.drop {
        CallbackResult::Drop
    } else {
        CallbackResult::Keep
    }
}

// -------------------------------------------------------------- timer thread

fn run_timer(shared: &Shared, stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) {
        let (cmds, wake_at) = {
            let mut core = shared.core();
            let now = shared.now();
            let cmds = core.tick(now);
            (cmds, core.next_wake(now))
        };
        execute(cmds);
        let wait = wake_at
            .map_or(STOP_POLL, |at| at.saturating_sub(shared.now()))
            .clamp(Duration::from_millis(1), STOP_POLL);
        shared.wake.wait(wait);
    }
}

// ------------------------------------------------------------ frontmost poll

fn run_frontmost(shared: &Shared, stop: &AtomicBool) {
    const POLL: Duration = Duration::from_millis(100);
    while !stop.load(Ordering::SeqCst) {
        if shared.track_apps.load(Ordering::Relaxed) {
            shared.front.refresh();
        } else {
            shared.front.clear();
        }
        sleep_unless_stopped(stop, POLL);
    }
}
