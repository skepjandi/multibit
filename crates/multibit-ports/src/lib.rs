//! Listening-port inventory and process termination.

pub mod process;

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum PortsError {
    #[error("failed to enumerate listeners: {0}")]
    Enumerate(String),
    #[error("refusing to terminate pid {0}")]
    Refused(u32),
    #[error("no process with pid {0}")]
    NoSuchProcess(u32),
    #[error("permission denied for pid {0}")]
    PermissionDenied(u32),
    #[error("pid {pid}: {reason}")]
    Failed { pid: u32, reason: String },
    #[error("nothing is listening on port {0}")]
    NothingListening(u16),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PortEntry {
    pub protocol: String,
    pub address: String,
    pub port: u16,
    pub pid: u32,
    pub process_name: String,
    pub process_path: String,
}

/// Every process currently listening on a socket (unbound port 0 sockets excluded), sorted by port then pid.
pub fn list() -> Result<Vec<PortEntry>, PortsError> {
    let mut entries: Vec<PortEntry> = listeners::get_all()
        .map_err(|e| PortsError::Enumerate(e.to_string()))?
        .into_iter()
        .filter(|l| l.socket.port() != 0)
        .map(|l| PortEntry {
            protocol: l.protocol.to_string(),
            address: l.socket.ip().to_string(),
            port: l.socket.port(),
            pid: l.process.pid,
            process_name: l.process.name,
            process_path: l.process.path,
        })
        .collect();
    entries.sort_by(|a, b| (a.port, a.pid, &a.protocol).cmp(&(b.port, b.pid, &b.protocol)));
    Ok(entries)
}

/// Forcefully terminate a process (the legacy `ports.kill`). Refuses protected pids.
pub fn terminate(pid: u32) -> Result<(), PortsError> {
    process::kill(pid, true)
}

/// Every listener on `port` (any protocol, any address).
pub fn find(port: u16) -> Result<Vec<PortEntry>, PortsError> {
    Ok(list()?.into_iter().filter(|e| e.port == port).collect())
}

/// Distinct owner pids of `entries`, in order, split into killable and protected.
fn owners(entries: &[PortEntry]) -> (Vec<u32>, Vec<u32>) {
    let mut pids: Vec<u32> = entries.iter().map(|e| e.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    pids.into_iter()
        .partition(|pid| !process::is_protected(*pid))
}

/// Kill every process listening on `port`; returns the pids that were signalled. Protected
/// pids are skipped; if they are the only owners the call is refused. If every kill attempt
/// failed the first error is returned, otherwise failures are skipped.
pub fn kill_port(port: u16, force: bool) -> Result<Vec<u32>, PortsError> {
    let entries = find(port)?;
    if entries.is_empty() {
        return Err(PortsError::NothingListening(port));
    }
    let (killable, protected) = owners(&entries);
    if killable.is_empty() {
        return Err(PortsError::Refused(protected[0]));
    }
    let mut killed = Vec::new();
    let mut first_error = None;
    for pid in killable {
        match process::kill(pid, force) {
            Ok(()) => killed.push(pid),
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    match (killed.is_empty(), first_error) {
        (true, Some(e)) => Err(e),
        _ => Ok(killed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn finds_a_listener_opened_by_this_process() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let entries = list().unwrap();
        assert!(entries
            .iter()
            .any(|e| e.port == port && e.pid == std::process::id()));
    }

    fn entry(port: u16, pid: u32) -> PortEntry {
        PortEntry {
            protocol: "TCP".into(),
            address: "0.0.0.0".into(),
            port,
            pid,
            process_name: String::new(),
            process_path: String::new(),
        }
    }

    #[test]
    fn find_returns_only_the_requested_port() {
        let a = TcpListener::bind("127.0.0.1:0").unwrap();
        let b = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = a.local_addr().unwrap().port();
        let found = find(port).unwrap();
        assert!(!found.is_empty() && found.iter().all(|e| e.port == port));
        drop(b);
    }

    #[test]
    fn owners_dedupe_and_separate_protected() {
        let me = std::process::id();
        let entries = [
            entry(1, 5000),
            entry(1, 5000),
            entry(1, 4000),
            entry(1, me),
            entry(1, 1),
        ];
        let (killable, protected) = owners(&entries);
        assert_eq!(killable, vec![4000, 5000]);
        assert_eq!(protected, vec![1, me]);
    }

    #[test]
    fn kill_port_refuses_when_only_this_process_listens() {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        assert!(matches!(kill_port(port, true), Err(PortsError::Refused(_))));
        assert!(
            TcpListener::bind(("127.0.0.1", port)).is_err(),
            "still bound"
        );
    }

    #[test]
    fn kill_port_with_no_listener_is_typed() {
        let port = {
            let s = TcpListener::bind("127.0.0.1:0").unwrap();
            s.local_addr().unwrap().port()
        };
        assert!(matches!(
            kill_port(port, false),
            Err(PortsError::NothingListening(p)) if p == port
        ));
    }

    #[test]
    fn refuses_to_terminate_self_and_init() {
        assert!(matches!(
            terminate(std::process::id()),
            Err(PortsError::Refused(_))
        ));
        assert!(matches!(terminate(1), Err(PortsError::Refused(_))));
    }
}
