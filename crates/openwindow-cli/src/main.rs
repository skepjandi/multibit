use clap::{Parser, Subcommand, ValueEnum};
use interprocess::local_socket::{prelude::*, GenericFilePath, GenericNamespaced, Stream};
use openwindow_core::{
    ipc::{endpoint, Endpoint},
    Request, Response,
};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "openwindow", version, about = "Control the openwindow daemon")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check the daemon is running
    Ping,
    /// CPU, memory, disk and network snapshot
    Stats,
    /// Listening ports and their owning processes
    Ports,
    /// Terminate the process with this pid
    Kill { pid: u32 },
    /// Application windows
    Windows {
        #[command(subcommand)]
        action: Option<WindowsAction>,
    },
    /// Call any daemon method with JSON params, e.g. `openwindow call downloads.list`
    Call {
        method: String,
        /// JSON object of params
        params: Option<String>,
    },
    /// Tiling window manager
    Tiling {
        #[command(subcommand)]
        action: TilingAction,
    },
    /// Show the effective configuration, or reload config.toml
    Config {
        #[command(subcommand)]
        action: Option<ConfigAction>,
    },
    /// Global hotkeys: bindings (default) or registration status
    Hotkeys {
        #[command(subcommand)]
        action: Option<HotkeysAction>,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    /// Re-read config.toml and apply it
    Reload,
}

#[derive(Subcommand)]
enum HotkeysAction {
    /// Every configured chord with its action and registration state
    List,
    /// Whether global hotkeys are active and permitted
    Status,
}

#[derive(Subcommand)]
enum WindowsAction {
    /// Windows that tiling manages (standard, not minimized)
    Managed,
    /// Move and resize a window
    SetFrame {
        id: u64,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    /// Raise and focus a window
    Focus { id: u64 },
}

#[derive(Clone, Copy, ValueEnum)]
enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    fn name(self) -> &'static str {
        match self {
            Dir::Left => "left",
            Dir::Right => "right",
            Dir::Up => "up",
            Dir::Down => "down",
        }
    }
}

#[derive(Subcommand)]
enum TilingAction {
    /// Workspaces, layouts and focus
    Status,
    /// Start tiling (needs Accessibility permission on macOS)
    Enable,
    /// Stop tiling and restore every window's original frame
    Disable,
    /// Move focus to the neighboring window
    Focus { direction: Dir },
    /// Swap the focused window with its neighbor
    Swap { direction: Dir },
    /// Switch to workspace N (1-10)
    Workspace { index: usize },
    /// Send the focused window to workspace N (1-10)
    MoveToWorkspace { index: usize },
    /// dwindle, tall, wide or fullscreen
    Layout { name: String },
    /// Float or re-tile the focused window
    ToggleFloat,
    /// Cycle the focused workspace through dwindle, tall, wide, fullscreen
    CycleLayout,
    /// Move focus to the display in this direction
    FocusDisplay { direction: Dir },
    /// Send the focused window to the display in this direction
    MoveToDisplay { direction: Dir },
    /// Reset the focused workspace's split ratio to the configured default
    Balance,
    /// Move the divider: right/down grow the main pane, left/up shrink it
    Resize {
        direction: Dir,
        /// Fraction of the display to move the divider by (0 < amount <= 0.8)
        #[arg(default_value_t = 0.05)]
        amount: f64,
    },
}

fn call(method: &str, params: Value) -> Result<Value, String> {
    let name = match endpoint() {
        Endpoint::Path(path) => path.to_fs_name::<GenericFilePath>(),
        Endpoint::Namespaced(name) => name.to_ns_name::<GenericNamespaced>(),
    }
    .map_err(|e| e.to_string())?;
    let stream = Stream::connect(name)
        .map_err(|e| format!("cannot reach openwindowd (is it running?): {e}"))?;
    let mut reader = BufReader::new(stream);
    let request = Request {
        id: 1,
        method: method.to_string(),
        params,
    };
    let mut line = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    line.push(b'\n');
    reader
        .get_mut()
        .write_all(&line)
        .map_err(|e| e.to_string())?;
    let mut reply = String::new();
    reader.read_line(&mut reply).map_err(|e| e.to_string())?;
    let response: Response = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    match response.error {
        Some(error) => Err(error),
        None => Ok(response.result.unwrap_or(Value::Null)),
    }
}

fn main() -> ExitCode {
    let (method, params) = match Cli::parse().command {
        Command::Ping => ("ping", Value::Null),
        Command::Stats => ("stats.snapshot", Value::Null),
        Command::Ports => ("ports.list", Value::Null),
        Command::Kill { pid } => ("ports.kill", json!({ "pid": pid })),
        Command::Windows { action: None } => ("windows.list", Value::Null),
        Command::Windows {
            action: Some(WindowsAction::Managed),
        } => ("windows.managed", Value::Null),
        Command::Windows {
            action:
                Some(WindowsAction::SetFrame {
                    id,
                    x,
                    y,
                    width,
                    height,
                }),
        } => (
            "windows.set_frame",
            json!({ "id": id, "x": x, "y": y, "width": width, "height": height }),
        ),
        Command::Windows {
            action: Some(WindowsAction::Focus { id }),
        } => ("windows.focus", json!({ "id": id })),
        Command::Call { method, params } => {
            let params = match params.as_deref().map(serde_json::from_str::<Value>) {
                None => Value::Null,
                Some(Ok(value)) => value,
                Some(Err(error)) => {
                    eprintln!("error: params is not valid JSON: {error}");
                    return ExitCode::FAILURE;
                }
            };
            return finish(call(&method, params));
        }
        Command::Tiling { action } => match action {
            TilingAction::Status => ("tiling.status", Value::Null),
            TilingAction::Enable => ("tiling.enable", json!({ "enabled": true })),
            TilingAction::Disable => ("tiling.enable", json!({ "enabled": false })),
            TilingAction::Focus { direction } => {
                ("tiling.focus", json!({ "direction": direction.name() }))
            }
            TilingAction::Swap { direction } => {
                ("tiling.swap", json!({ "direction": direction.name() }))
            }
            TilingAction::Workspace { index } => ("tiling.workspace", json!({ "index": index })),
            TilingAction::MoveToWorkspace { index } => {
                ("tiling.move_to_workspace", json!({ "index": index }))
            }
            TilingAction::Layout { name } => ("tiling.layout", json!({ "layout": name })),
            TilingAction::ToggleFloat => ("tiling.toggle_float", Value::Null),
            TilingAction::CycleLayout => ("tiling.cycle_layout", Value::Null),
            TilingAction::FocusDisplay { direction } => (
                "tiling.focus_display",
                json!({ "direction": direction.name() }),
            ),
            TilingAction::MoveToDisplay { direction } => (
                "tiling.move_to_display",
                json!({ "direction": direction.name() }),
            ),
            TilingAction::Balance => ("tiling.balance", Value::Null),
            TilingAction::Resize { direction, amount } => (
                "tiling.resize",
                json!({ "direction": direction.name(), "amount": amount }),
            ),
        },
        Command::Config { action: None } => ("config.get", Value::Null),
        Command::Config {
            action: Some(ConfigAction::Reload),
        } => ("config.reload", Value::Null),
        Command::Hotkeys { action: None }
        | Command::Hotkeys {
            action: Some(HotkeysAction::List),
        } => ("hotkeys.list", Value::Null),
        Command::Hotkeys {
            action: Some(HotkeysAction::Status),
        } => ("hotkeys.status", Value::Null),
    };
    finish(call(method, params))
}

fn finish(result: Result<Value, String>) -> ExitCode {
    match result {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
