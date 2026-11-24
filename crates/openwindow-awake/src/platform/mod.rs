//! OS mechanisms behind small traits so the service is testable without touching the machine.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod other;
#[cfg(windows)]
mod windows;

/// Holds the machine awake. Dropping the implementation releases everything.
pub trait Inhibitor: Send {
    /// `Err` with the reason when this OS or session has no keep-awake mechanism at all.
    fn availability(&self) -> Result<(), String>;
    /// Hold exactly these locks; `false` releases that lock.
    fn apply(&mut self, system: bool, display: bool) -> Result<(), String>;
}

/// Keep running with the lid closed.
pub trait ClosedDisplay: Send {
    fn apply(&mut self, enabled: bool) -> Result<(), String>;
}

/// Input idle time and the screen saver.
pub trait Idle: Send {
    fn idle_secs(&mut self) -> Result<u64, String>;
    fn start_screensaver(&mut self) -> Result<(), String>;
}

pub struct Backends {
    pub inhibitor: Box<dyn Inhibitor>,
    pub closed_display: Box<dyn ClosedDisplay>,
    pub idle: Box<dyn Idle>,
}

#[cfg(target_os = "linux")]
use linux as native;
#[cfg(target_os = "macos")]
use macos as native;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
use other as native;
#[cfg(windows)]
use windows as native;

pub fn system() -> Backends {
    native::backends()
}
