//! `multibit update ...`: thin client of the `update.*` methods.

use clap::{Subcommand, ValueEnum};
use serde_json::{json, Value};
use std::time::Duration;

/// How the CLI reaches the daemon (`call` in `main.rs`; a fake in the tests).
pub type Call<'a> = &'a dyn Fn(&str, Value) -> Result<Value, String>;

#[derive(Clone, Copy, ValueEnum)]
pub enum Toggle {
    On,
    Off,
}

#[derive(Subcommand)]
pub enum UpdateAction {
    /// The running version, the newest known release and the state of any install (default)
    Status,
    /// Ask GitHub for the newest release
    Check,
    /// Download, verify and stage the newest release. Nothing is replaced until `apply`
    Install {
        /// Replace the app and restart it as soon as the download is staged
        #[arg(long)]
        apply: bool,
    },
    /// Replace the installed app with the staged download, then restart it
    Apply,
    /// Switch the daily background check on or off
    Auto { state: Toggle },
}

const POLL: Duration = Duration::from_millis(500);

pub fn run(action: UpdateAction, call: Call) -> Result<Value, String> {
    run_with(action, call, &|| std::thread::sleep(POLL), &|line| {
        eprintln!("{line}")
    })
}

fn run_with(
    action: UpdateAction,
    call: Call,
    sleep: &dyn Fn(),
    say: &dyn Fn(&str),
) -> Result<Value, String> {
    match action {
        UpdateAction::Status => call("update.status", Value::Null),
        UpdateAction::Check => call("update.check", Value::Null),
        UpdateAction::Apply => apply(call, say),
        UpdateAction::Auto { state } => call(
            "update.set_auto_check",
            json!({ "enabled": matches!(state, Toggle::On) }),
        ),
        UpdateAction::Install { apply: now } => {
            let status = install(call, sleep, say)?;
            if now && status["phase"] == "ready" {
                return apply(call, say);
            }
            Ok(status)
        }
    }
}

fn apply(call: Call, say: &dyn Fn(&str)) -> Result<Value, String> {
    let status = call("update.apply", Value::Null)?;
    say("MultiBit is quitting and will reopen as the new version.");
    Ok(status)
}

/// Starts the install and waits until it is staged or has failed.
fn install(call: Call, sleep: &dyn Fn(), say: &dyn Fn(&str)) -> Result<Value, String> {
    let status = call("update.check", Value::Null)?;
    if status["available"] != true {
        say(&format!(
            "MultiBit {} is the newest version.",
            status["current"].as_str().unwrap_or("?")
        ));
        return Ok(status);
    }
    let mut status = call("update.install", Value::Null)?;
    let mut shown = -1_i64;
    loop {
        match status["phase"].as_str() {
            Some("ready") => {
                say(&format!(
                    "MultiBit {} is downloaded, verified and ready.",
                    status["latest"].as_str().unwrap_or("?")
                ));
                return Ok(status);
            }
            Some("failed") => {
                return Err(status["error"]
                    .as_str()
                    .unwrap_or("the update failed")
                    .to_owned())
            }
            Some("downloading") => {
                let percent = (status["progress"].as_f64().unwrap_or(0.0) * 100.0) as i64;
                if percent / 10 != shown / 10 {
                    say(&format!("downloading {percent}%"));
                    shown = percent;
                }
            }
            _ => {}
        }
        sleep();
        status = call("update.status", Value::Null)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn status(phase: &str, progress: f64) -> Value {
        json!({ "phase": phase, "progress": progress, "available": true,
                "current": "0.0.2", "latest": "0.0.3", "error": null })
    }

    /// A daemon that answers `update.*` from a script and records the methods it was asked.
    fn run_script(
        action: UpdateAction,
        mut replies: Vec<Value>,
    ) -> (Result<Value, String>, Vec<String>, Vec<String>) {
        replies.reverse();
        let replies = RefCell::new(replies);
        let asked = RefCell::new(Vec::new());
        let said = RefCell::new(Vec::new());
        let result = run_with(
            action,
            &|method, _| {
                asked.borrow_mut().push(method.to_owned());
                replies
                    .borrow_mut()
                    .pop()
                    .ok_or_else(|| "unexpected call".to_owned())
            },
            &|| {},
            &|line| said.borrow_mut().push(line.to_owned()),
        );
        (result, asked.into_inner(), said.into_inner())
    }

    #[test]
    fn install_waits_for_the_download_and_stops_before_applying() {
        let replies = vec![
            status("idle", 0.0),
            status("downloading", 0.0),
            status("downloading", 0.55),
            status("staging", 1.0),
            status("ready", 1.0),
        ];
        let (result, asked, said) = run_script(UpdateAction::Install { apply: false }, replies);
        assert_eq!(result.unwrap()["phase"], "ready");
        assert_eq!(
            asked,
            [
                "update.check",
                "update.install",
                "update.status",
                "update.status",
                "update.status"
            ]
        );
        assert!(said.iter().any(|l| l == "downloading 55%"), "{said:?}");
    }

    #[test]
    fn install_apply_replaces_the_app_after_staging() {
        let replies = vec![
            status("idle", 0.0),
            status("ready", 1.0),
            status("ready", 1.0),
        ];
        let (result, asked, _) = run_script(UpdateAction::Install { apply: true }, replies);
        assert!(result.is_ok());
        assert_eq!(asked, ["update.check", "update.install", "update.apply"]);
    }

    #[test]
    fn install_reports_the_daemons_failure_and_skips_when_up_to_date() {
        let mut failed = status("failed", 0.3);
        failed["error"] = json!("the download does not match its published SHA-256");
        let replies = vec![status("idle", 0.0), status("downloading", 0.0), failed];
        let (result, _, _) = run_script(UpdateAction::Install { apply: true }, replies);
        assert!(result.unwrap_err().contains("SHA-256"));

        let mut current = status("idle", 0.0);
        current["available"] = json!(false);
        let (result, asked, said) =
            run_script(UpdateAction::Install { apply: true }, vec![current]);
        assert!(result.is_ok());
        assert_eq!(asked, ["update.check"]);
        assert!(said[0].contains("newest"), "{said:?}");
    }
}
