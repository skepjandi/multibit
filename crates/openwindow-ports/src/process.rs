//! Process termination and priority with safety refusals.

use crate::PortsError;
use std::sync::OnceLock;
use sysinfo::{Pid, ProcessesToUpdate, System};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Low,
    Normal,
    High,
}

impl Priority {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "low" => Some(Self::Low),
            "normal" => Some(Self::Normal),
            "high" => Some(Self::High),
            _ => None,
        }
    }
}

fn parent_pid() -> Option<u32> {
    static PARENT: OnceLock<Option<u32>> = OnceLock::new();
    *PARENT.get_or_init(|| {
        let me = Pid::from_u32(std::process::id());
        let mut system = System::new();
        system.refresh_processes(ProcessesToUpdate::Some(&[me]), true);
        system.process(me)?.parent().map(|p| p.as_u32())
    })
}

/// True for pids that must never be signalled: 0, 1, this process and its parent (the
/// launcher/supervisor of the daemon).
pub fn is_protected(pid: u32) -> bool {
    pid <= 1 || pid == std::process::id() || Some(pid) == parent_pid()
}

fn guard(pid: u32) -> Result<(), PortsError> {
    if is_protected(pid) {
        Err(PortsError::Refused(pid))
    } else {
        Ok(())
    }
}

/// Stop a process. `force` is an immediate, uncatchable kill (SIGKILL / TerminateProcess);
/// otherwise a polite request (SIGTERM; Windows has no equivalent for arbitrary processes, so
/// it also terminates).
pub fn kill(pid: u32, force: bool) -> Result<(), PortsError> {
    guard(pid)?;
    imp::kill(pid, force)
}

pub fn set_priority(pid: u32, priority: Priority) -> Result<(), PortsError> {
    guard(pid)?;
    imp::set_priority(pid, priority)
}

#[cfg(unix)]
mod imp {
    use super::Priority;
    use crate::PortsError;

    fn errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    fn map_errno(pid: u32, code: i32, what: &str) -> PortsError {
        match code {
            libc::ESRCH => PortsError::NoSuchProcess(pid),
            libc::EPERM | libc::EACCES => PortsError::PermissionDenied(pid),
            _ => PortsError::Failed {
                pid,
                reason: format!("{what}: {}", std::io::Error::from_raw_os_error(code)),
            },
        }
    }

    pub fn kill(pid: u32, force: bool) -> Result<(), PortsError> {
        // A pid above i32::MAX would wrap negative and signal a process group.
        let raw = i32::try_from(pid).map_err(|_| PortsError::Refused(pid))?;
        let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
        // SAFETY: plain syscall with integer arguments; `raw` is a positive pid.
        if unsafe { libc::kill(raw, signal) } == 0 {
            Ok(())
        } else {
            Err(map_errno(pid, errno(), "kill"))
        }
    }

    pub fn set_priority(pid: u32, priority: Priority) -> Result<(), PortsError> {
        let id = libc::id_t::from(pid);
        let nice = match priority {
            Priority::Low => 10,
            Priority::Normal => 0,
            Priority::High => -5,
        };
        // Raising priority (negative nice) normally needs root; that surfaces as PermissionDenied.
        // SAFETY: plain syscalls with integer arguments.
        let rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, id as _, nice) };
        if rc == 0 {
            Ok(())
        } else {
            Err(map_errno(pid, errno(), "setpriority"))
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Priority;
    use crate::PortsError;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Threading::{
        OpenProcess, SetPriorityClass, TerminateProcess, ABOVE_NORMAL_PRIORITY_CLASS,
        BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_ACCESS_RIGHTS,
        PROCESS_SET_INFORMATION, PROCESS_TERMINATE,
    };

    const ERROR_ACCESS_DENIED: u32 = 5;
    const ERROR_INVALID_PARAMETER: u32 = 87;

    fn map_error(pid: u32, error: &windows::core::Error, what: &str) -> PortsError {
        // HRESULT_FROM_WIN32 keeps the Win32 code in the low 16 bits.
        match error.code().0 as u32 & 0xFFFF {
            ERROR_INVALID_PARAMETER => PortsError::NoSuchProcess(pid),
            ERROR_ACCESS_DENIED => PortsError::PermissionDenied(pid),
            _ => PortsError::Failed {
                pid,
                reason: format!("{what}: {error}"),
            },
        }
    }

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle was returned by OpenProcess and is closed exactly once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<Handle, PortsError> {
        // SAFETY: plain call; the returned handle is owned by `Handle`.
        unsafe { OpenProcess(access, false, pid) }
            .map(Handle)
            .map_err(|e| map_error(pid, &e, "OpenProcess"))
    }

    pub fn kill(pid: u32, _force: bool) -> Result<(), PortsError> {
        let handle = open(pid, PROCESS_TERMINATE)?;
        // SAFETY: `handle` is a live process handle with PROCESS_TERMINATE access.
        unsafe { TerminateProcess(handle.0, 1) }.map_err(|e| map_error(pid, &e, "TerminateProcess"))
    }

    pub fn set_priority(pid: u32, priority: Priority) -> Result<(), PortsError> {
        let class = match priority {
            Priority::Low => BELOW_NORMAL_PRIORITY_CLASS,
            Priority::Normal => NORMAL_PRIORITY_CLASS,
            Priority::High => ABOVE_NORMAL_PRIORITY_CLASS,
        };
        let handle = open(pid, PROCESS_SET_INFORMATION)?;
        // SAFETY: `handle` is a live process handle with PROCESS_SET_INFORMATION access.
        unsafe { SetPriorityClass(handle.0, class) }
            .map_err(|e| map_error(pid, &e, "SetPriorityClass"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_pids() {
        assert!(is_protected(0));
        assert!(is_protected(1));
        assert!(is_protected(std::process::id()));
        if let Some(parent) = parent_pid() {
            assert!(is_protected(parent));
        }
    }

    #[test]
    fn refuses_before_touching_the_os() {
        assert!(matches!(kill(0, true), Err(PortsError::Refused(0))));
        assert!(matches!(
            set_priority(std::process::id(), Priority::Low),
            Err(PortsError::Refused(_))
        ));
    }

    #[test]
    fn priority_names() {
        assert_eq!(Priority::parse("high"), Some(Priority::High));
        assert_eq!(Priority::parse("urgent"), None);
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::process::{Child, Command, Stdio};

        fn sleeper() -> Child {
            Command::new("sleep")
                .arg("60")
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        }

        #[test]
        fn term_and_force_kill_a_child() {
            for force in [false, true] {
                let mut child = sleeper();
                kill(child.id(), force).unwrap();
                let status = child.wait().unwrap();
                assert!(!status.success());
            }
        }

        #[test]
        fn lowering_priority_of_a_child_works() {
            let mut child = sleeper();
            set_priority(child.id(), Priority::Low).unwrap();
            // SAFETY: plain syscall.
            let nice = unsafe { libc::getpriority(libc::PRIO_PROCESS, child.id() as _) };
            assert_eq!(nice, 10);
            child.kill().unwrap();
            child.wait().unwrap();
        }

        #[test]
        fn missing_pid_is_a_typed_error() {
            let mut child = sleeper();
            let pid = child.id();
            child.kill().unwrap();
            child.wait().unwrap();
            assert!(matches!(
                kill(pid, true),
                Err(PortsError::NoSuchProcess(p)) if p == pid
            ));
        }
    }
}
