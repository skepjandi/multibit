//! Drive Alive: a tiny write and delete on each chosen volume so external drives do not spin
//! down while the machine is held awake.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MARKER: &str = ".openwindow-drive-alive";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub last_ms: Option<u64>,
    pub error: Option<String>,
}

pub fn touch(volume: &Path) -> Result<(), String> {
    let path = volume.join(MARKER);
    let write = || -> std::io::Result<()> {
        let mut file = fs::File::create(&path)?;
        file.write_all(b"1")?;
        file.sync_all()?;
        fs::remove_file(&path)
    };
    write().map_err(|e| format!("{}: {e}", volume.display()))
}

/// Runs a round on a short-lived thread: a spun-down or hung volume blocks that thread, never
/// the service loop. A new round starts only when the previous one has finished.
#[derive(Default)]
pub struct Runner {
    busy: Arc<AtomicBool>,
    report: Arc<Mutex<Report>>,
    last_round: Option<Instant>,
}

impl Runner {
    pub fn report(&self) -> Report {
        self.report.lock().map(|r| r.clone()).unwrap_or_default()
    }

    /// Start a round when `interval` has passed since the last one.
    pub fn tick(&mut self, volumes: &[String], interval: Duration, now_ms: u64) {
        let due = self.last_round.map_or(true, |t| t.elapsed() >= interval);
        if !due || volumes.is_empty() || self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        self.last_round = Some(Instant::now());
        let volumes = volumes.to_vec();
        let busy = Arc::clone(&self.busy);
        let report = Arc::clone(&self.report);
        let spawned = std::thread::Builder::new()
            .name("openwindow-drive-alive".into())
            .spawn({
                let busy = Arc::clone(&busy);
                move || {
                    let errors: Vec<String> = volumes
                        .iter()
                        .filter_map(|v| touch(Path::new(v)).err())
                        .collect();
                    if let Ok(mut r) = report.lock() {
                        r.last_ms = Some(now_ms);
                        r.error = (!errors.is_empty()).then(|| errors.join("; "));
                    }
                    busy.store(false, Ordering::Release);
                }
            });
        if let Err(e) = spawned {
            busy.store(false, Ordering::Release);
            if let Ok(mut r) = self.report.lock() {
                r.error = Some(format!("cannot start the drive-alive thread: {e}"));
            }
        }
    }

    #[cfg(test)]
    fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_leaves_no_file_behind() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path()).unwrap();
        assert!(!dir.path().join(MARKER).exists());
    }

    #[test]
    fn touch_reports_a_missing_volume() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("gone");
        assert!(touch(&missing).unwrap_err().contains("gone"));
    }

    #[test]
    fn runner_reports_success_and_failure() {
        let dir = tempfile::tempdir().unwrap();
        let mut runner = Runner::default();
        let good = dir.path().display().to_string();
        runner.tick(&[good], Duration::from_secs(60), 42);
        while runner.is_busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            runner.report(),
            Report {
                last_ms: Some(42),
                error: None
            }
        );

        let mut runner = Runner::default();
        let bad = dir.path().join("missing").display().to_string();
        runner.tick(&[bad], Duration::from_secs(60), 7);
        while runner.is_busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runner.report().error.is_some());
    }

    #[test]
    fn runner_waits_for_the_interval() {
        let dir = tempfile::tempdir().unwrap();
        let volume = dir.path().display().to_string();
        let mut runner = Runner::default();
        runner.tick(std::slice::from_ref(&volume), Duration::from_secs(3600), 1);
        while runner.is_busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
        runner.tick(std::slice::from_ref(&volume), Duration::from_secs(3600), 2);
        assert_eq!(runner.report().last_ms, Some(1));
    }
}
