//! Process listing. Never exposes command lines or environments.

use serde::Serialize;
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind, Users};

pub const DEFAULT_LIMIT: usize = 200;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    /// Share of one core (can exceed 100 for multi-threaded processes).
    pub cpu_percent: f32,
    pub memory: u64,
    pub status: String,
    pub user: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Cpu,
    Memory,
    Pid,
    Name,
}

impl SortKey {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "cpu" => Some(Self::Cpu),
            "memory" => Some(Self::Memory),
            "pid" => Some(Self::Pid),
            "name" => Some(Self::Name),
            _ => None,
        }
    }
}

/// Filter (case-insensitive substring of name), sort and truncate. Pure.
pub fn arrange(
    mut list: Vec<ProcessInfo>,
    sort: SortKey,
    limit: usize,
    filter: Option<&str>,
) -> Vec<ProcessInfo> {
    if let Some(needle) = filter.filter(|f| !f.is_empty()) {
        let needle = needle.to_lowercase();
        list.retain(|p| p.name.to_lowercase().contains(&needle));
    }
    match sort {
        SortKey::Cpu => list.sort_by(|a, b| {
            b.cpu_percent
                .total_cmp(&a.cpu_percent)
                .then(a.pid.cmp(&b.pid))
        }),
        SortKey::Memory => list.sort_by(|a, b| b.memory.cmp(&a.memory).then(a.pid.cmp(&b.pid))),
        SortKey::Pid => list.sort_by_key(|p| p.pid),
        SortKey::Name => list.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.pid.cmp(&b.pid))
        }),
    }
    list.truncate(limit);
    list
}

/// Keeps a sysinfo `System` between calls: per-process CPU is a delta since the last refresh.
pub struct ProcessLister {
    system: System,
    users: Users,
    last_refresh: Instant,
}

impl Default for ProcessLister {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessLister {
    pub fn new() -> Self {
        let mut lister = Self {
            system: System::new(),
            users: Users::new_with_refreshed_list(),
            last_refresh: Instant::now(),
        };
        lister.refresh();
        lister
    }

    fn refresh(&mut self) {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_user(UpdateKind::OnlyIfNotSet),
        );
        self.last_refresh = Instant::now();
    }

    /// CPU readings need a minimum interval between refreshes; wait out the remainder so a
    /// call right after another (or after startup) is still meaningful.
    fn wait_for_interval(&self) {
        let min: Duration = sysinfo::MINIMUM_CPU_UPDATE_INTERVAL;
        if let Some(remaining) = min.checked_sub(self.last_refresh.elapsed()) {
            std::thread::sleep(remaining);
        }
    }

    pub fn list(&mut self, sort: SortKey, limit: usize, filter: Option<&str>) -> Vec<ProcessInfo> {
        self.wait_for_interval();
        self.refresh();
        let all = self
            .system
            .processes()
            .values()
            .map(|p| ProcessInfo {
                pid: p.pid().as_u32(),
                parent_pid: p.parent().map(|pid| pid.as_u32()),
                name: p.name().to_string_lossy().into_owned(),
                cpu_percent: p.cpu_usage(),
                memory: p.memory(),
                status: p.status().to_string(),
                user: p
                    .user_id()
                    .and_then(|uid| self.users.get_user_by_id(uid))
                    .map(|u| u.name().to_owned()),
            })
            .collect();
        arrange(all, sort, limit, filter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, name: &str, cpu: f32, memory: u64) -> ProcessInfo {
        ProcessInfo {
            pid,
            parent_pid: None,
            name: name.into(),
            cpu_percent: cpu,
            memory,
            status: "Run".into(),
            user: None,
        }
    }

    fn sample() -> Vec<ProcessInfo> {
        vec![
            p(3, "zsh", 1.0, 30),
            p(1, "Alpha", 50.0, 10),
            p(2, "beta", 50.0, 20),
            p(4, "ALPHABET", 0.0, 40),
        ]
    }

    fn pids(list: &[ProcessInfo]) -> Vec<u32> {
        list.iter().map(|p| p.pid).collect()
    }

    #[test]
    fn sorts_by_each_key() {
        assert_eq!(
            pids(&arrange(sample(), SortKey::Cpu, 10, None)),
            [1, 2, 3, 4]
        );
        assert_eq!(
            pids(&arrange(sample(), SortKey::Memory, 10, None)),
            [4, 3, 2, 1]
        );
        assert_eq!(
            pids(&arrange(sample(), SortKey::Pid, 10, None)),
            [1, 2, 3, 4]
        );
        assert_eq!(
            pids(&arrange(sample(), SortKey::Name, 10, None)),
            [1, 4, 2, 3]
        );
    }

    #[test]
    fn filters_case_insensitively_and_limits() {
        assert_eq!(
            pids(&arrange(sample(), SortKey::Pid, 10, Some("alpha"))),
            [1, 4]
        );
        assert_eq!(arrange(sample(), SortKey::Pid, 2, None).len(), 2);
        assert_eq!(arrange(sample(), SortKey::Pid, 10, Some("")).len(), 4);
    }

    #[test]
    fn sort_key_names() {
        assert_eq!(SortKey::parse("memory"), Some(SortKey::Memory));
        assert_eq!(SortKey::parse("bogus"), None);
        assert_eq!(SortKey::default(), SortKey::Cpu);
    }

    #[test]
    fn live_list_contains_this_process_without_command_line() {
        let mut lister = ProcessLister::new();
        let list = lister.list(SortKey::Pid, 100_000, None);
        let me = list.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(me.memory > 0);
        let json = serde_json::to_value(me).unwrap();
        assert!(json.get("cmd").is_none() && json.get("environ").is_none());
    }
}
