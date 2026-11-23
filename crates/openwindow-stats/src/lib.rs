//! System performance: one-shot snapshots, a 1 Hz history sampler with alert rules,
//! process listing and hardware sensors.

pub mod alerts;
pub mod history;
pub mod monitor;
pub mod processes;
pub mod sensors;

pub use alerts::{AlertEngine, AlertError, AlertsView, Metric, Rule};
pub use history::{History, Reading, Sample};
pub use monitor::{Clock, DataSource, Monitor, SysinfoSource, SystemClock};
pub use processes::{ProcessInfo, ProcessLister, SortKey};
pub use sensors::Sensors;

use serde::{Deserialize, Serialize};
use std::time::Instant;
use sysinfo::{Disks, Networks, ProcessesToUpdate, System, MINIMUM_CPU_UPDATE_INTERVAL};

const TOP_PROCESSES: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub hostname: Option<String>,
    pub os: Option<String>,
    pub uptime_secs: u64,
    pub cpu_percent: f32,
    pub cpu_per_core: Vec<f32>,
    pub memory: Memory,
    pub disks: Vec<DiskStat>,
    pub networks: Vec<NetStat>,
    pub top_processes: Vec<ProcessStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Memory {
    pub total: u64,
    pub used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskStat {
    pub name: String,
    pub mount_point: String,
    pub total: u64,
    pub available: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetStat {
    pub interface: String,
    pub received_total: u64,
    pub transmitted_total: u64,
    pub received_delta: u64,
    pub transmitted_delta: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessStat {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f32,
    pub memory: u64,
}

/// Keeps sysinfo state between samples; CPU and network deltas need a previous sample.
pub struct Collector {
    system: System,
    disks: Disks,
    networks: Networks,
    last_refresh: Instant,
}

impl Default for Collector {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector {
    pub fn new() -> Self {
        let mut system = System::new_all();
        system.refresh_all();
        Self {
            system,
            disks: Disks::new_with_refreshed_list(),
            networks: Networks::new_with_refreshed_list(),
            last_refresh: Instant::now(),
        }
    }

    /// CPU usage and network deltas are measured since the previous refresh (the constructor
    /// counts as one). If that was too recent for a meaningful reading — notably the first
    /// snapshot right after start-up — wait out the remainder (at most 200 ms) first.
    pub fn snapshot(&mut self) -> Snapshot {
        if let Some(remaining) =
            MINIMUM_CPU_UPDATE_INTERVAL.checked_sub(self.last_refresh.elapsed())
        {
            std::thread::sleep(remaining);
        }
        self.last_refresh = Instant::now();
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.system.refresh_processes(ProcessesToUpdate::All, true);
        self.disks.refresh(true);
        self.networks.refresh(true);

        let mut top_processes: Vec<ProcessStat> = self
            .system
            .processes()
            .values()
            .map(|p| ProcessStat {
                pid: p.pid().as_u32(),
                name: p.name().to_string_lossy().into_owned(),
                cpu_percent: p.cpu_usage(),
                memory: p.memory(),
            })
            .collect();
        top_processes.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent));
        top_processes.truncate(TOP_PROCESSES);

        Snapshot {
            hostname: System::host_name(),
            os: System::long_os_version(),
            uptime_secs: System::uptime(),
            cpu_percent: self.system.global_cpu_usage(),
            cpu_per_core: self.system.cpus().iter().map(|c| c.cpu_usage()).collect(),
            memory: Memory {
                total: self.system.total_memory(),
                used: self.system.used_memory(),
                swap_total: self.system.total_swap(),
                swap_used: self.system.used_swap(),
            },
            disks: self
                .disks
                .list()
                .iter()
                .map(|d| DiskStat {
                    name: d.name().to_string_lossy().into_owned(),
                    mount_point: d.mount_point().to_string_lossy().into_owned(),
                    total: d.total_space(),
                    available: d.available_space(),
                })
                .collect(),
            networks: self
                .networks
                .iter()
                .map(|(name, n)| NetStat {
                    interface: name.clone(),
                    received_total: n.total_received(),
                    transmitted_total: n.total_transmitted(),
                    received_delta: n.received(),
                    transmitted_delta: n.transmitted(),
                })
                .collect(),
            top_processes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_reports_memory_and_cores() {
        let mut collector = Collector::new();
        let snap = collector.snapshot();
        assert!(snap.memory.total > 0);
        assert!(!snap.cpu_per_core.is_empty());
        assert!(snap.top_processes.len() <= TOP_PROCESSES);
    }
}
