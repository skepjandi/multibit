//! `SetThreadExecutionState`. The flags belong to the calling thread, so one dedicated thread
//! applies every change and clears them when the inhibitor is dropped.

use super::{Backends, ClosedDisplay, Idle, Inhibitor};
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    EXECUTION_STATE,
};

type Request = (EXECUTION_STATE, mpsc::Sender<bool>);

struct ExecutionState {
    tx: Option<mpsc::Sender<Request>>,
    worker: Option<JoinHandle<()>>,
}

impl ExecutionState {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel::<Request>();
        let worker = std::thread::Builder::new()
            .name("openwindow-awake-exec-state".into())
            .spawn(move || {
                while let Ok((flags, reply)) = rx.recv() {
                    // SAFETY: plain Win32 call with a valid flag combination.
                    let previous = unsafe { SetThreadExecutionState(flags) };
                    let _ = reply.send(previous.0 != 0);
                }
                // SAFETY: as above; clears this thread's requirements before it exits.
                unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
            })
            .ok();
        Self {
            tx: worker.as_ref().map(|_| tx),
            worker,
        }
    }
}

impl Inhibitor for ExecutionState {
    fn availability(&self) -> Result<(), String> {
        if self.tx.is_some() {
            Ok(())
        } else {
            Err("cannot start the power-request thread".into())
        }
    }

    fn apply(&mut self, system: bool, display: bool) -> Result<(), String> {
        let tx = self
            .tx
            .as_ref()
            .ok_or("the power-request thread is not running")?;
        let mut flags = ES_CONTINUOUS;
        if system {
            flags |= ES_SYSTEM_REQUIRED;
        }
        if display {
            flags |= ES_DISPLAY_REQUIRED;
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        tx.send((flags, reply_tx))
            .map_err(|_| "the power-request thread stopped".to_string())?;
        match reply_rx.recv() {
            Ok(true) => Ok(()),
            Ok(false) => Err("SetThreadExecutionState failed".into()),
            Err(_) => Err("the power-request thread stopped".into()),
        }
    }
}

impl Drop for ExecutionState {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Unsupported;

impl ClosedDisplay for Unsupported {
    fn apply(&mut self, enabled: bool) -> Result<(), String> {
        if enabled {
            Err("closed-display mode is not supported on Windows (change the lid action in Power Options)".into())
        } else {
            Ok(())
        }
    }
}

impl Idle for Unsupported {
    fn idle_secs(&mut self) -> Result<u64, String> {
        Err("the screen saver option is not supported on Windows".into())
    }

    fn start_screensaver(&mut self) -> Result<(), String> {
        Err("the screen saver option is not supported on Windows".into())
    }
}

pub fn backends() -> Backends {
    Backends {
        inhibitor: Box::new(ExecutionState::new()),
        closed_display: Box::new(Unsupported),
        idle: Box::new(Unsupported),
    }
}
