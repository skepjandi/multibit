//! The background sampler: feeds readings into [`History`] and the alert engine.

use crate::alerts::{self, AlertEngine, AlertError, AlertsView, Rule};
use crate::history::{History, Reading, Sample};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sysinfo::{
    Components, CpuRefreshKind, Disks, MemoryRefreshKind, Networks, ProcessRefreshKind,
    ProcessesToUpdate, System,
};

/// Produces one [`Reading`] per call. Implementations hold their own previous-sample state.
pub trait DataSource: Send {
    fn read(&mut self) -> Reading;
}

/// Wall clock in unix seconds, injectable so tests control time.
pub trait Clock: Send + Sync {
    fn now(&self) -> f64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }
}

struct Shared {
    history: History,
    alerts: AlertEngine,
}

struct Inner {
    shared: Mutex<Shared>,
    clock: Arc<dyn Clock>,
    rules_path: Option<PathBuf>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        // A poisoned lock only means a sampler panicked mid-update; the data is still usable.
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ingest(&self, reading: &Reading) {
        let now = self.clock.now();
        let mut shared = self.lock();
        if let Some(sample) = shared.history.record(now, reading) {
            shared.alerts.evaluate(sample.t, &sample);
        }
    }
}

pub struct Monitor {
    inner: Arc<Inner>,
    worker: Mutex<Option<(Sender<()>, JoinHandle<()>)>>,
}

impl Monitor {
    /// `rules_path` is where alert rules persist; existing rules are loaded from it.
    pub fn new(clock: Arc<dyn Clock>, rules_path: Option<PathBuf>) -> Self {
        let rules = rules_path
            .as_deref()
            .map(alerts::load_rules)
            .unwrap_or_default();
        // Persisted rules were validated on save; a hand-edited invalid file is dropped.
        let rules = if AlertEngine::validate(&rules).is_ok() {
            rules
        } else {
            Vec::new()
        };
        Self {
            inner: Arc::new(Inner {
                shared: Mutex::new(Shared {
                    history: History::default(),
                    alerts: AlertEngine::new(rules),
                }),
                clock,
                rules_path,
            }),
            worker: Mutex::new(None),
        }
    }

    /// Record one reading as if the sampler had taken it now.
    pub fn ingest(&self, reading: &Reading) {
        self.inner.ingest(reading);
    }

    /// Start sampling every `interval`. No-op if already running.
    pub fn start(&self, mut source: Box<dyn DataSource>, interval: Duration) {
        let mut worker = self.worker.lock().unwrap_or_else(|e| e.into_inner());
        if worker.is_some() {
            return;
        }
        let (stop, stopped) = mpsc::channel::<()>();
        let inner = Arc::clone(&self.inner);
        let spawned = std::thread::Builder::new()
            .name("openwindow-sampler".into())
            .spawn(move || loop {
                inner.ingest(&source.read());
                match stopped.recv_timeout(interval) {
                    Err(RecvTimeoutError::Timeout) => {}
                    Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                }
            });
        if let Ok(handle) = spawned {
            *worker = Some((stop, handle));
        }
    }

    /// Stop the sampler thread and wait for it.
    pub fn stop(&self) {
        let worker = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((stop, handle)) = worker {
            let _ = stop.send(());
            let _ = handle.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Samples from the last `seconds`, oldest first.
    pub fn history(&self, seconds: u64) -> Vec<Sample> {
        let now = self.inner.clock.now().max(0.0) as u64;
        self.inner.lock().history.since(now.saturating_sub(seconds))
    }

    pub fn set_rules(&self, rules: Vec<Rule>) -> Result<(), AlertError> {
        AlertEngine::validate(&rules)?;
        let now = self.inner.clock.now().max(0.0) as u64;
        let mut shared = self.inner.lock();
        if let Some(path) = &self.inner.rules_path {
            alerts::save_rules(path, &rules)?;
        }
        shared.alerts.set_rules(rules, now)
    }

    pub fn alerts(&self) -> AlertsView {
        self.inner.lock().alerts.view()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How many reads between refreshes of the slowly-changing, costlier data.
const SLOW_EVERY: u32 = 5;

/// Real machine data via sysinfo. One long-lived instance; refreshes only what it reports.
pub struct SysinfoSource {
    system: System,
    networks: Networks,
    disks: Disks,
    components: Components,
    reads: u32,
    /// Disk bytes per read interval, averaged over the last process refresh.
    disk_io: (u64, u64),
    disk_used_percent: Option<f32>,
    temperature: Option<f32>,
}

impl Default for SysinfoSource {
    fn default() -> Self {
        Self::new()
    }
}

fn is_loopback(name: &str) -> bool {
    name == "lo" || name == "lo0" || name.starts_with("Loopback")
}

impl SysinfoSource {
    /// Primes CPU, network and disk-IO baselines so the first real read has valid deltas.
    pub fn new() -> Self {
        let mut system = System::new();
        system.refresh_cpu_usage();
        system.refresh_memory();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_disk_usage(),
        );
        let mut source = Self {
            system,
            networks: Networks::new_with_refreshed_list(),
            disks: Disks::new_with_refreshed_list(),
            components: Components::new_with_refreshed_list(),
            reads: 0,
            disk_io: (0, 0),
            disk_used_percent: None,
            temperature: None,
        };
        source.refresh_slow();
        source
    }

    fn refresh_slow(&mut self) {
        // Walking every process is the sampler's most expensive step (~hundreds of syscalls),
        // so it runs on the slow cadence; sysinfo reports bytes since the previous refresh,
        // which we spread evenly over the intervals in between.
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_disk_usage(),
        );
        let (mut read, mut written) = (0u64, 0u64);
        for process in self.system.processes().values() {
            let usage = process.disk_usage();
            read = read.saturating_add(usage.read_bytes);
            written = written.saturating_add(usage.written_bytes);
        }
        self.disk_io = (
            read / u64::from(SLOW_EVERY),
            written / u64::from(SLOW_EVERY),
        );
        self.disks.refresh(true);
        self.disk_used_percent = self
            .disks
            .list()
            .iter()
            .filter(|d| d.total_space() > 0)
            .map(|d| {
                let used = d.total_space().saturating_sub(d.available_space());
                used as f32 / d.total_space() as f32 * 100.0
            })
            .reduce(f32::max);
        self.components.refresh(true);
        self.temperature = self
            .components
            .iter()
            .filter_map(|c| c.temperature())
            .filter(|t| t.is_finite() && *t > 0.0)
            .reduce(f32::max);
    }
}

impl DataSource for SysinfoSource {
    fn read(&mut self) -> Reading {
        self.system
            .refresh_cpu_specifics(CpuRefreshKind::nothing().with_cpu_usage());
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        self.networks.refresh(true);
        self.reads = self.reads.wrapping_add(1);
        if self.reads % SLOW_EVERY == 0 {
            self.refresh_slow();
        }

        let (mut rx, mut tx) = (0u64, 0u64);
        for (name, data) in &self.networks {
            if !is_loopback(name) {
                rx = rx.saturating_add(data.received());
                tx = tx.saturating_add(data.transmitted());
            }
        }
        let (read, written) = self.disk_io;
        Reading {
            cpu: self.system.global_cpu_usage(),
            memory_used: self.system.used_memory(),
            memory_total: self.system.total_memory(),
            net_rx_bytes: rx,
            net_tx_bytes: tx,
            disk_read_bytes: Some(read),
            disk_write_bytes: Some(written),
            disk_used_percent: self.disk_used_percent,
            temperature: self.temperature,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::Metric;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct FakeClock(AtomicU64);
    impl FakeClock {
        fn advance(&self, secs: u64) {
            self.0.fetch_add(secs, Ordering::SeqCst);
        }
    }
    impl Clock for Arc<FakeClock> {
        fn now(&self) -> f64 {
            self.0.load(Ordering::SeqCst) as f64
        }
    }

    fn monitor(path: Option<PathBuf>) -> (Monitor, Arc<FakeClock>) {
        let clock = Arc::new(FakeClock(AtomicU64::new(1000)));
        (Monitor::new(Arc::new(clock.clone()), path), clock)
    }

    fn cpu(cpu: f32) -> Reading {
        Reading {
            cpu,
            memory_total: 100,
            memory_used: 10,
            ..Reading::default()
        }
    }

    #[test]
    fn history_window_follows_the_fake_clock() {
        let (m, clock) = monitor(None);
        for _ in 0..10 {
            m.ingest(&cpu(5.0));
            clock.advance(1);
        }
        // primed at 1000; samples 1001..=1009
        assert_eq!(m.history(3600).len(), 9);
        assert_eq!(
            m.history(2).iter().map(|s| s.t).collect::<Vec<_>>(),
            vec![1008, 1009]
        );
    }

    #[test]
    fn alerts_fire_and_clear_through_the_monitor() {
        let (m, clock) = monitor(None);
        m.set_rules(vec![Rule {
            id: "r".into(),
            metric: Metric::Cpu,
            above: 50.0,
            for_secs: 2,
        }])
        .unwrap();
        for value in [90.0, 90.0, 90.0, 90.0, 90.0, 5.0] {
            m.ingest(&cpu(value));
            clock.advance(1);
        }
        let view = m.alerts();
        assert!(view.active.is_empty());
        assert_eq!(view.history.len(), 1);
        assert_eq!(view.history[0].started, 1001);
        assert_eq!(view.history[0].ended, Some(1005));
        assert_eq!(view.history[0].peak, 90.0);
    }

    #[test]
    fn rules_persist_across_monitors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alerts.json");
        let (m, _) = monitor(Some(path.clone()));
        let rule = Rule {
            id: "r".into(),
            metric: Metric::Disk,
            above: 90.0,
            for_secs: 60,
        };
        m.set_rules(vec![rule.clone()]).unwrap();
        let (m2, _) = monitor(Some(path));
        assert_eq!(m2.alerts().rules, vec![rule]);
    }

    #[test]
    fn invalid_rules_are_not_persisted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alerts.json");
        let (m, _) = monitor(Some(path.clone()));
        let bad = Rule {
            id: String::new(),
            metric: Metric::Cpu,
            above: 1.0,
            for_secs: 1,
        };
        assert!(m.set_rules(vec![bad]).is_err());
        assert!(!path.exists());
    }

    struct Counting(Arc<AtomicU64>);
    impl DataSource for Counting {
        fn read(&mut self) -> Reading {
            self.0.fetch_add(1, Ordering::SeqCst);
            cpu(1.0)
        }
    }

    #[test]
    fn sampler_thread_reads_until_stopped() {
        let (m, _) = monitor(None);
        let reads = Arc::new(AtomicU64::new(0));
        m.start(Box::new(Counting(reads.clone())), Duration::from_millis(5));
        assert!(m.is_running());
        while reads.load(Ordering::SeqCst) < 3 {
            std::thread::sleep(Duration::from_millis(2));
        }
        m.stop();
        assert!(!m.is_running());
        let after = reads.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(reads.load(Ordering::SeqCst), after);
    }

    #[test]
    fn real_source_reports_sane_values() {
        let mut source = SysinfoSource::new();
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let r = source.read();
        assert!(r.memory_total > 0 && r.memory_used <= r.memory_total);
        assert!((0.0..=100.0).contains(&r.cpu));
    }
}
