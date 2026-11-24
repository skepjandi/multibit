//! systemd-logind inhibitor locks (`systemd-inhibit`), `xprintidle` and `xdg-screensaver`.

use super::{Backends, ClosedDisplay, Idle, Inhibitor};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// How long a fresh `systemd-inhibit` gets to fail before it counts as holding the lock.
const SPAWN_CHECK: Duration = Duration::from_millis(150);

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

/// One `systemd-inhibit` child holding a lock of kind `what`. The child runs a loop that ends
/// once the daemon's pid disappears, so a killed daemon cannot leave the machine awake.
struct Lock {
    what: Option<String>,
    child: Option<Child>,
}

impl Lock {
    fn new() -> Self {
        Self {
            what: None,
            child: None,
        }
    }

    fn set(&mut self, what: Option<&str>) -> Result<(), String> {
        if self.what.as_deref() == what && self.child.is_some() == what.is_some() {
            return Ok(());
        }
        self.release();
        let Some(what) = what else {
            return Ok(());
        };
        let mut child = Command::new("systemd-inhibit")
            .args([
                &format!("--what={what}"),
                "--who=OpenWindow",
                "--why=Keep-awake session",
                "--mode=block",
                "sh",
                "-c",
                "while kill -0 \"$0\" 2>/dev/null; do sleep 2; done",
                &std::process::id().to_string(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run systemd-inhibit: {e}"))?;
        std::thread::sleep(SPAWN_CHECK);
        if let Ok(Some(status)) = child.try_wait() {
            let mut message = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = stderr.read_to_string(&mut message);
            }
            return Err(format!(
                "systemd-inhibit exited ({status}): {}",
                message.trim()
            ));
        }
        self.what = Some(what.to_string());
        self.child = Some(child);
        Ok(())
    }

    fn release(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.what = None;
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.release();
    }
}

struct KeepAwake(Lock);

impl Inhibitor for KeepAwake {
    fn availability(&self) -> Result<(), String> {
        if on_path("systemd-inhibit") {
            Ok(())
        } else {
            Err("systemd-inhibit was not found; keep-awake needs systemd-logind".into())
        }
    }

    // `idle` is what stops the screen from blanking in desktops that honor logind idle
    // inhibition; a desktop that ignores it can still blank the display.
    fn apply(&mut self, system: bool, display: bool) -> Result<(), String> {
        let what = match (system, display) {
            (_, true) => Some("sleep:idle"),
            (true, false) => Some("sleep"),
            (false, false) => None,
        };
        self.0.set(what)
    }
}

struct LidSwitch(Lock);

impl ClosedDisplay for LidSwitch {
    fn apply(&mut self, enabled: bool) -> Result<(), String> {
        self.0.set(enabled.then_some("handle-lid-switch"))
    }
}

struct X11Idle;

impl Idle for X11Idle {
    fn idle_secs(&mut self) -> Result<u64, String> {
        if !on_path("xprintidle") {
            return Err("xprintidle is not installed (needed to measure input idle time)".into());
        }
        let output = Command::new("xprintidle")
            .output()
            .map_err(|e| format!("cannot run xprintidle: {e}"))?;
        let millis: u64 = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .map_err(|_| {
                "xprintidle did not print a number (is there an X11 display?)".to_string()
            })?;
        Ok(millis / 1000)
    }

    fn start_screensaver(&mut self) -> Result<(), String> {
        let status = Command::new("xdg-screensaver")
            .arg("activate")
            .status()
            .map_err(|e| format!("cannot run xdg-screensaver: {e}"))?;
        status
            .success()
            .then_some(())
            .ok_or_else(|| "xdg-screensaver activate failed".to_string())
    }
}

pub fn backends() -> Backends {
    Backends {
        inhibitor: Box::new(KeepAwake(Lock::new())),
        closed_display: Box::new(LidSwitch(Lock::new())),
        idle: Box::new(X11Idle),
    }
}
