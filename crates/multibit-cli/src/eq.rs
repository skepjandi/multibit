//! `multibit eq ...`: thin client of the `eq.*` methods (the Equalizer APO feature set).

use clap::{Subcommand, ValueEnum};
use serde_json::{json, Value};
use std::io::Read;
use std::path::PathBuf;

/// How the CLI reaches the daemon (`call` in `main.rs`; a fake in the tests).
pub type Call<'a> = &'a dyn Fn(&str, Value) -> Result<Value, String>;

#[derive(Subcommand)]
pub enum EqAction {
    /// Whether the equalizer is on and running, the devices, load and any configuration problems (default)
    Status,
    /// Start relaying audio through the filter chain
    Enable,
    Disable,
    /// Capture and playback devices
    Devices,
    /// Change settings (any subset); `default` selects the system default device
    Set {
        /// Device the system audio is routed into (a loopback or virtual device)
        #[arg(long)]
        input: Option<String>,
        /// Device that plays the processed audio
        #[arg(long)]
        output: Option<String>,
        #[arg(long, value_enum)]
        mode: Option<ModeArg>,
        /// Jitter buffer between the two device clocks, 5 to 500 ms
        #[arg(long)]
        prefill_ms: Option<u32>,
        /// Playback volume for LoudnessCorrection, 0 to 100
        #[arg(long)]
        volume: Option<f64>,
        /// Main configuration file inside the configuration folder
        #[arg(long)]
        config_file: Option<String>,
    },
    /// Configuration files in the configuration folder
    Files,
    /// Print a configuration file (the main one by default)
    Show {
        file: Option<String>,
    },
    /// Save a configuration file from a local file, `--text`, or standard input
    Write {
        /// Name inside the configuration folder (the main file by default)
        #[arg(long)]
        file: Option<String>,
        /// Read the contents from this local file
        #[arg(long, conflicts_with = "text")]
        from: Option<PathBuf>,
        #[arg(long)]
        text: Option<String>,
    },
    /// Copy a filter file (Room EQ Wizard, AutoEq, ...) into the configuration folder; add it with an Include line
    Import {
        path: PathBuf,
        /// Name inside the configuration folder (the original file name by default)
        #[arg(long)]
        name: Option<String>,
    },
    Delete {
        file: String,
    },
    /// Check a file or text and list problems
    Validate {
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        sample_rate: Option<u32>,
        #[arg(long)]
        channels: Option<u32>,
        /// Pretend this is the device name for Device: lines
        #[arg(long)]
        device: Option<String>,
    },
    /// Frequency response of a file or text, per channel
    Response {
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long, default_value_t = 20.0)]
        low: f64,
        #[arg(long, default_value_t = 20000.0)]
        high: f64,
        /// Rows to print (table) or compute (--json)
        #[arg(long, default_value_t = 16)]
        points: u32,
        #[arg(long)]
        sample_rate: Option<u32>,
        #[arg(long)]
        channels: Option<u32>,
        /// Print every channel and frequency as JSON
        #[arg(long)]
        json: bool,
    },
    /// Run the configuration over noise and report CPU load and latency
    Benchmark {
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long, default_value_t = 2.0)]
        seconds: f64,
        #[arg(long)]
        sample_rate: Option<u32>,
        #[arg(long)]
        channels: Option<u32>,
    },
    /// Filter types, commands, channel names, expression constants and functions
    Catalog,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ModeArg {
    Playback,
    Capture,
}

pub enum Output {
    Json(Value),
    Text(String),
}

fn compact(pairs: Vec<(&str, Option<Value>)>) -> Value {
    Value::Object(
        pairs
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k.to_string(), v)))
            .collect(),
    )
}

fn device_choice(value: &str) -> Value {
    if value.eq_ignore_ascii_case("default") {
        Value::Null
    } else {
        json!(value)
    }
}

pub fn run(action: EqAction, call: Call) -> Result<Output, String> {
    let json = |r: Result<Value, String>| r.map(Output::Json);
    match action {
        EqAction::Status => json(call("eq.status", Value::Null)),
        EqAction::Enable => json(call("eq.enable", json!({ "enabled": true }))),
        EqAction::Disable => json(call("eq.enable", json!({ "enabled": false }))),
        EqAction::Devices => json(call("eq.devices", Value::Null)),
        EqAction::Files => json(call("eq.config_files", Value::Null)),
        EqAction::Catalog => json(call("eq.catalog", Value::Null)),
        EqAction::Set {
            input,
            output,
            mode,
            prefill_ms,
            volume,
            config_file,
        } => {
            let params = compact(vec![
                ("input", input.as_deref().map(device_choice)),
                ("output", output.as_deref().map(device_choice)),
                (
                    "mode",
                    mode.map(|m| {
                        json!(match m {
                            ModeArg::Playback => "playback",
                            ModeArg::Capture => "capture",
                        })
                    }),
                ),
                ("prefill_ms", prefill_ms.map(|v| json!(v))),
                ("volume_percent", volume.map(|v| json!(v))),
                ("config_file", config_file.map(|v| json!(v))),
            ]);
            if params.as_object().is_some_and(|o| o.is_empty()) {
                return Err("nothing to change; see `multibit eq set --help`".into());
            }
            json(call("eq.set_settings", params))
        }
        EqAction::Show { file } => {
            let reply = call(
                "eq.config_read",
                compact(vec![("file", file.map(|f| json!(f)))]),
            )?;
            Ok(Output::Text(
                reply["text"].as_str().unwrap_or_default().to_string(),
            ))
        }
        EqAction::Write { file, from, text } => {
            let text = match (from, text) {
                (Some(path), _) => std::fs::read_to_string(&path)
                    .map_err(|e| format!("cannot read {}: {e}", path.display()))?,
                (None, Some(text)) => text,
                (None, None) => {
                    let mut text = String::new();
                    std::io::stdin()
                        .read_to_string(&mut text)
                        .map_err(|e| format!("cannot read standard input: {e}"))?;
                    text
                }
            };
            json(call(
                "eq.config_write",
                compact(vec![
                    ("file", file.map(|f| json!(f))),
                    ("text", Some(json!(text))),
                ]),
            ))
        }
        EqAction::Import { path, name } => {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            let name = match name {
                Some(n) => n,
                None => path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or("cannot derive a name; pass --name")?
                    .to_string(),
            };
            let reply = call("eq.config_write", json!({ "file": name, "text": text }))?;
            Ok(Output::Json(json!({
                "imported": name,
                "add_to_config": format!("Include: {name}"),
                "diagnostics": reply["diagnostics"],
            })))
        }
        EqAction::Delete { file } => json(call("eq.config_delete", json!({ "file": file }))),
        EqAction::Validate {
            file,
            text,
            sample_rate,
            channels,
            device,
        } => json(call(
            "eq.validate",
            compact(vec![
                ("file", file.map(|f| json!(f))),
                ("text", text.map(|t| json!(t))),
                ("sample_rate", sample_rate.map(|v| json!(v))),
                ("channels", channels.map(|v| json!(v))),
                ("device", device.map(|v| json!(v))),
            ]),
        )),
        EqAction::Response {
            file,
            text,
            low,
            high,
            points,
            sample_rate,
            channels,
            json: as_json,
        } => {
            let compute = if as_json { points } else { 256 };
            let reply = call(
                "eq.response",
                compact(vec![
                    ("file", file.map(|f| json!(f))),
                    ("text", text.map(|t| json!(t))),
                    ("low", Some(json!(low))),
                    ("high", Some(json!(high))),
                    ("points", Some(json!(compute))),
                    ("sample_rate", sample_rate.map(|v| json!(v))),
                    ("channels", channels.map(|v| json!(v))),
                ]),
            )?;
            if as_json {
                Ok(Output::Json(reply))
            } else {
                Ok(Output::Text(response_table(&reply, points as usize)))
            }
        }
        EqAction::Benchmark {
            file,
            text,
            seconds,
            sample_rate,
            channels,
        } => json(call(
            "eq.benchmark",
            compact(vec![
                ("file", file.map(|f| json!(f))),
                ("text", text.map(|t| json!(t))),
                ("seconds", Some(json!(seconds))),
                ("sample_rate", sample_rate.map(|v| json!(v))),
                ("channels", channels.map(|v| json!(v))),
            ]),
        )),
    }
}

/// Picks `rows` evenly spaced (in index, which is logarithmic in frequency) points per channel.
fn response_table(reply: &Value, rows: usize) -> String {
    let freqs: Vec<f64> = reply["frequencies"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let channels = reply["channels"].as_array().cloned().unwrap_or_default();
    if freqs.is_empty() || channels.is_empty() {
        return "no response data".into();
    }
    let rows = rows.clamp(2, freqs.len());
    let pick = |i: usize| i * (freqs.len() - 1) / (rows - 1);
    let mut out = String::from("   Hz");
    for c in &channels {
        out.push_str(&format!("{:>9}", c["name"].as_str().unwrap_or("?")));
    }
    out.push('\n');
    for row in 0..rows {
        let i = pick(row);
        out.push_str(&format!("{:>5.0}", freqs[i]));
        for c in &channels {
            let db = c["response_db"][i].as_f64().unwrap_or(f64::NAN);
            out.push_str(&format!("{db:>+9.2}"));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "peak {:+.2} dB\n",
        reply["peak_db"].as_f64().unwrap_or(0.0)
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn run_with(action: EqAction, reply: Value) -> (Result<Output, String>, Vec<(String, Value)>) {
        let calls = RefCell::new(Vec::new());
        let call = |method: &str, params: Value| {
            calls.borrow_mut().push((method.to_string(), params));
            Ok(reply.clone())
        };
        let result = run(action, &call);
        (result, calls.into_inner())
    }

    #[test]
    fn set_sends_only_the_given_fields_and_maps_default_to_null() {
        let (_, calls) = run_with(
            EqAction::Set {
                input: Some("default".into()),
                output: Some("Speakers".into()),
                mode: Some(ModeArg::Capture),
                prefill_ms: None,
                volume: Some(40.0),
                config_file: None,
            },
            Value::Null,
        );
        assert_eq!(calls[0].0, "eq.set_settings");
        assert_eq!(
            calls[0].1,
            json!({ "input": null, "output": "Speakers", "mode": "capture", "volume_percent": 40.0 })
        );
        let (result, calls) = run_with(
            EqAction::Set {
                input: None,
                output: None,
                mode: None,
                prefill_ms: None,
                volume: None,
                config_file: None,
            },
            Value::Null,
        );
        assert!(result.is_err() && calls.is_empty());
    }

    #[test]
    fn write_text_and_show() {
        let (_, calls) = run_with(
            EqAction::Write {
                file: Some("room.txt".into()),
                from: None,
                text: Some("Preamp: -3 dB\n".into()),
            },
            json!({}),
        );
        assert_eq!(
            calls[0].1,
            json!({ "file": "room.txt", "text": "Preamp: -3 dB\n" })
        );
        let (result, _) = run_with(
            EqAction::Show { file: None },
            json!({ "text": "Preamp: 0 dB\n" }),
        );
        assert!(matches!(result, Ok(Output::Text(t)) if t == "Preamp: 0 dB\n"));
    }

    #[test]
    fn import_names_the_file_and_suggests_the_include() {
        let dir = std::env::temp_dir().join(format!("multibit-eq-cli-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rew.txt");
        std::fs::write(&path, "Filter 1: ON PK Fc 50 Hz Gain -3 dB Q 10\n").unwrap();
        let (result, calls) = run_with(
            EqAction::Import { path, name: None },
            json!({ "diagnostics": [] }),
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(calls[0].1["file"], "rew.txt");
        let Ok(Output::Json(v)) = result else {
            panic!()
        };
        assert_eq!(v["add_to_config"], "Include: rew.txt");
    }

    #[test]
    fn response_table_samples_the_curve() {
        let reply = json!({
            "frequencies": [20.0, 200.0, 2000.0, 20000.0],
            "channels": [{ "name": "L", "response_db": [0.0, 1.5, -3.0, 0.0] }],
            "peak_db": 1.5,
        });
        let table = response_table(&reply, 4);
        assert!(table.contains("20000"));
        assert!(table.contains("+1.50") && table.contains("-3.00"));
        assert!(table.ends_with("peak +1.50 dB\n"));
    }
}
