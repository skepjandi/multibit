//! Operating systems without a keep-awake mechanism: everything reports why.

use super::{Backends, ClosedDisplay, Idle, Inhibitor};

const REASON: &str = "keep-awake is not supported on this operating system";

struct Unsupported;

impl Inhibitor for Unsupported {
    fn availability(&self) -> Result<(), String> {
        Err(REASON.into())
    }

    fn apply(&mut self, system: bool, display: bool) -> Result<(), String> {
        if system || display {
            Err(REASON.into())
        } else {
            Ok(())
        }
    }
}

impl ClosedDisplay for Unsupported {
    fn apply(&mut self, enabled: bool) -> Result<(), String> {
        if enabled {
            Err(REASON.into())
        } else {
            Ok(())
        }
    }
}

impl Idle for Unsupported {
    fn idle_secs(&mut self) -> Result<u64, String> {
        Err(REASON.into())
    }

    fn start_screensaver(&mut self) -> Result<(), String> {
        Err(REASON.into())
    }
}

pub fn backends() -> Backends {
    Backends {
        inhibitor: Box::new(Unsupported),
        closed_display: Box::new(Unsupported),
        idle: Box::new(Unsupported),
    }
}
