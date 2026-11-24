//! External command runner with a hard deadline.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const SHORT: Duration = Duration::from_secs(5);
/// `system_profiler` can take several seconds on a cold start.
#[cfg(target_os = "macos")]
pub const PROFILER: Duration = Duration::from_secs(10);

/// Runs `program args`, returning stdout as lossy UTF-8. The error text is suitable for
/// `Environment::unsupported`: it names the command and never includes its output.
pub fn run(program: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Parsers match English labels.
        .env("LC_ALL", "C")
        .env("LANG", "C");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{program} not found"),
        _ => format!("{program} failed: {e}"),
    })?;

    // Drain stdout on a thread so a large output cannot fill the pipe and stall the child.
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| format!("{program} failed: no stdout pipe"))?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "{program} failed: timed out after {}s",
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} failed: {e}"));
            }
        }
    };

    let bytes = reader
        .join()
        .map_err(|_| format!("{program} failed: output reader panicked"))?;
    if !status.success() {
        return Err(format!("{program} failed: {status}"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_command_is_not_found() {
        let err = run("openwindow-no-such-binary", &[], SHORT).unwrap_err();
        assert_eq!(err, "openwindow-no-such-binary not found");
    }

    #[cfg(unix)]
    #[test]
    fn captures_stdout_and_reports_failure() {
        assert_eq!(run("sh", &["-c", "printf hi"], SHORT).unwrap(), "hi");
        assert!(run("sh", &["-c", "exit 3"], SHORT)
            .unwrap_err()
            .starts_with("sh failed"));
    }

    #[cfg(unix)]
    #[test]
    fn kills_on_timeout() {
        let err = run("sh", &["-c", "sleep 5"], Duration::from_millis(100)).unwrap_err();
        assert!(err.contains("timed out"), "{err}");
    }
}
