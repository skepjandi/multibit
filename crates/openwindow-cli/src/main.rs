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
    /// Find and remove junk: caches, logs, trash, project build output, installers.
    /// Lists what it finds; nothing is deleted without --apply.
    Clean {
        /// system, browser, developer, project, installer (repeatable). Default: system,
        /// browser and developer; project and installer files must be asked for by name.
        #[arg(long = "group", short = 'g')]
        groups: Vec<String>,
        /// Directory to search for project build output (repeatable)
        #[arg(long = "root")]
        roots: Vec<String>,
        /// Leave project output newer than this many days alone
        #[arg(long)]
        min_age_days: Option<u64>,
        /// Delete everything listed
        #[arg(long)]
        apply: bool,
    },
    /// Where the disk space went under a directory (default: home)
    Disk {
        path: Option<String>,
        /// Number of entries to show
        #[arg(long)]
        limit: Option<u64>,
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
    /// Menu bar manager: hide, show, arrange and search menu bar items (macOS only)
    Menubar {
        #[command(subcommand)]
        action: MenubarAction,
    },
    /// Clipboard history
    Clipboard {
        #[command(subcommand)]
        action: Option<ClipboardAction>,
    },
}

#[derive(Subcommand)]
enum ClipboardAction {
    /// Entries, pinned first then newest (default); optionally filtered
    List {
        /// Words that must all appear in the entry
        query: Option<String>,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// The full text of one entry
    Get {
        id: u64,
    },
    /// Put an entry back on the clipboard
    Copy {
        id: u64,
    },
    /// Keep an entry at the top; it is never evicted
    Pin {
        id: u64,
    },
    Unpin {
        id: u64,
    },
    Remove {
        id: u64,
    },
    /// Delete the history (pinned entries stay unless --all)
    Clear {
        #[arg(long)]
        all: bool,
    },
    /// Stop recording copies
    Pause,
    Resume,
    /// Keep at most N unpinned entries
    Limit {
        max_items: usize,
    },
    /// Recording state, entry count and any clipboard error
    Status,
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

/// Section a menu bar item can live in.
#[derive(Clone, Copy, ValueEnum)]
enum Section {
    Visible,
    Hidden,
    AlwaysHidden,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Section::Visible => "visible",
            Section::Hidden => "hidden",
            Section::AlwaysHidden => "always_hidden",
        }
    }
}

/// Sections that can be expanded or collapsed.
#[derive(Clone, Copy, ValueEnum)]
enum Collapsible {
    Hidden,
    AlwaysHidden,
}

impl Collapsible {
    fn name(self) -> &'static str {
        match self {
            Collapsible::Hidden => "hidden",
            Collapsible::AlwaysHidden => "always_hidden",
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Permission {
    Accessibility,
    ScreenRecording,
}

impl Permission {
    fn name(self) -> &'static str {
        match self {
            Permission::Accessibility => "accessibility",
            Permission::ScreenRecording => "screen_recording",
        }
    }
}

#[derive(Subcommand)]
enum MenubarAction {
    /// Helper state, permissions, sections and display (works while the helper is down)
    Status,
    /// Reveal a section (default: hidden)
    Show {
        #[arg(value_enum, default_value = "hidden")]
        section: Collapsible,
    },
    /// Hide a section again (default: hidden)
    Hide {
        #[arg(value_enum, default_value = "hidden")]
        section: Collapsible,
    },
    /// Toggle a section (default: hidden)
    Toggle {
        #[arg(value_enum, default_value = "hidden")]
        section: Collapsible,
    },
    /// List menu bar items, left to right
    Items {
        #[arg(long, value_enum)]
        section: Option<Section>,
        /// Include OpenWindow's own control items
        #[arg(long)]
        include_own: bool,
    },
    /// Move an item to a section, optionally next to another item (needs Accessibility)
    Move {
        /// Item id, `<pid>:<window id>` as printed by `items`
        id: String,
        #[arg(long, value_enum)]
        section: Section,
        #[arg(long, conflicts_with = "after")]
        before: Option<String>,
        #[arg(long)]
        after: Option<String>,
    },
    /// Click an item, revealing it first if it is hidden (needs Accessibility)
    Click {
        id: String,
        /// Right click instead of left
        #[arg(long)]
        right: bool,
    },
    /// Find items by owner or title (case-insensitive)
    Search { query: String },
    /// The separate bar that shows hidden items under the menu bar
    Bar {
        #[command(subcommand)]
        action: BarAction,
    },
    /// Open the item search panel (`hide` closes it)
    SearchPanel {
        #[command(subcommand)]
        action: Option<PanelAction>,
    },
    /// Show settings (default) or deep-merge a JSON object into them
    Settings {
        #[command(subcommand)]
        action: Option<MenubarSettingsAction>,
    },
    /// Menu bar item spacing (restarts apps that show menu bar items)
    Spacing {
        #[command(subcommand)]
        action: SpacingAction,
    },
    /// Toggle the divider icons
    Icons,
    /// Toggle hiding of application menus
    AppMenus,
    /// Ask macOS for a permission the menu bar manager needs
    Permissions {
        #[arg(value_enum)]
        which: Permission,
    },
}

#[derive(Subcommand)]
enum BarAction {
    Show {
        #[arg(long, value_enum)]
        section: Option<Collapsible>,
    },
    Hide,
    Toggle {
        #[arg(long, value_enum)]
        section: Option<Collapsible>,
    },
}

#[derive(Subcommand)]
enum PanelAction {
    Show,
    Hide,
}

#[derive(Subcommand)]
enum MenubarSettingsAction {
    Get,
    /// e.g. `openwindow menubar settings set '{"show_on_hover": true}'`
    Set {
        json: String,
    },
}

#[derive(Subcommand)]
enum SpacingAction {
    /// Apply the given (or configured) spacing and padding. Quits and reopens every app that
    /// owns a menu bar item, so it only previews (a dry run) unless --yes is given.
    Apply {
        #[arg(long)]
        spacing: Option<u32>,
        #[arg(long)]
        padding: Option<u32>,
        /// Really write the setting and restart the affected apps
        #[arg(long)]
        yes: bool,
    },
    /// Restore the system default spacing (also restarts apps: preview unless --yes)
    Reset {
        /// Really delete the setting and restart the affected apps
        #[arg(long)]
        yes: bool,
    },
}

fn section_params(section: Collapsible) -> Value {
    json!({ "section": section.name() })
}

fn optional_section(section: Option<Collapsible>) -> Value {
    section.map_or(Value::Null, section_params)
}

/// Map a `menubar` subcommand to its protocol method and params.
fn menubar_request(action: MenubarAction) -> Result<(&'static str, Value), String> {
    Ok(match action {
        MenubarAction::Status => ("menubar.status", Value::Null),
        MenubarAction::Show { section } => ("menubar.show", section_params(section)),
        MenubarAction::Hide { section } => ("menubar.hide", section_params(section)),
        MenubarAction::Toggle { section } => ("menubar.toggle", section_params(section)),
        MenubarAction::Items {
            section,
            include_own,
        } => {
            let mut params = serde_json::Map::new();
            if let Some(section) = section {
                params.insert("section".into(), json!(section.name()));
            }
            if include_own {
                params.insert("include_own".into(), json!(true));
            }
            ("menubar.items", Value::Object(params))
        }
        MenubarAction::Move {
            id,
            section,
            before,
            after,
        } => {
            let mut params = json!({ "id": id, "section": section.name() });
            if let Some(before) = before {
                params["before"] = json!(before);
            }
            if let Some(after) = after {
                params["after"] = json!(after);
            }
            ("menubar.move", params)
        }
        MenubarAction::Click { id, right } => (
            "menubar.click",
            json!({ "id": id, "button": if right { "right" } else { "left" } }),
        ),
        MenubarAction::Search { query } => ("menubar.search", json!({ "query": query })),
        MenubarAction::Bar { action } => match action {
            BarAction::Show { section } => ("menubar.bar.show", optional_section(section)),
            BarAction::Hide => ("menubar.bar.hide", Value::Null),
            BarAction::Toggle { section } => ("menubar.bar.toggle", optional_section(section)),
        },
        MenubarAction::SearchPanel { action } => match action {
            None | Some(PanelAction::Show) => ("menubar.search.show", Value::Null),
            Some(PanelAction::Hide) => ("menubar.search.hide", Value::Null),
        },
        MenubarAction::Settings { action } => match action {
            None | Some(MenubarSettingsAction::Get) => ("menubar.settings.get", Value::Null),
            Some(MenubarSettingsAction::Set { json }) => {
                let patch: Value = serde_json::from_str(&json)
                    .map_err(|e| format!("settings is not valid JSON: {e}"))?;
                if !patch.is_object() {
                    return Err("settings must be a JSON object".into());
                }
                ("menubar.settings.set", patch)
            }
        },
        MenubarAction::Spacing { action } => match action {
            SpacingAction::Apply {
                spacing,
                padding,
                yes,
            } => {
                let mut params = serde_json::Map::new();
                params.insert("dry_run".into(), json!(!yes));
                if let Some(spacing) = spacing {
                    params.insert("spacing".into(), json!(spacing));
                }
                if let Some(padding) = padding {
                    params.insert("padding".into(), json!(padding));
                }
                ("menubar.spacing.apply", Value::Object(params))
            }
            SpacingAction::Reset { yes } => ("menubar.spacing.reset", json!({ "dry_run": !yes })),
        },
        MenubarAction::Icons => ("menubar.divider_icons.toggle", Value::Null),
        MenubarAction::AppMenus => ("menubar.app_menus.toggle", Value::Null),
        MenubarAction::Permissions { which } => (
            "menubar.permissions.request",
            json!({ "which": which.name() }),
        ),
    })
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
        Command::Clean {
            groups,
            roots,
            min_age_days,
            apply,
        } => return clean(groups, roots, min_age_days, apply),
        Command::Disk { path, limit } => ("disk.analyze", json!({ "path": path, "limit": limit })),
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
        Command::Clipboard { action } => match action.unwrap_or(ClipboardAction::List {
            query: None,
            limit: None,
        }) {
            ClipboardAction::List { query, limit } => (
                "clipboard.list",
                json!({ "query": query.unwrap_or_default(), "limit": limit }),
            ),
            ClipboardAction::Get { id } => ("clipboard.get", json!({ "id": id })),
            ClipboardAction::Copy { id } => ("clipboard.copy", json!({ "id": id })),
            ClipboardAction::Pin { id } => ("clipboard.pin", json!({ "id": id, "pinned": true })),
            ClipboardAction::Unpin { id } => {
                ("clipboard.pin", json!({ "id": id, "pinned": false }))
            }
            ClipboardAction::Remove { id } => ("clipboard.remove", json!({ "id": id })),
            ClipboardAction::Clear { all } => ("clipboard.clear", json!({ "keep_pinned": !all })),
            ClipboardAction::Pause => ("clipboard.pause", json!({ "paused": true })),
            ClipboardAction::Resume => ("clipboard.pause", json!({ "paused": false })),
            ClipboardAction::Limit { max_items } => {
                ("clipboard.set_limit", json!({ "max_items": max_items }))
            }
            ClipboardAction::Status => ("clipboard.status", Value::Null),
        },
        Command::Hotkeys { action: None }
        | Command::Hotkeys {
            action: Some(HotkeysAction::List),
        } => ("hotkeys.list", Value::Null),
        Command::Hotkeys {
            action: Some(HotkeysAction::Status),
        } => ("hotkeys.status", Value::Null),
        Command::Menubar { action } => match menubar_request(action) {
            Ok(request) => request,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    finish(call(method, params))
}

/// Scan, then (with `--apply`) delete exactly what the scan listed. Deletion is a second request
/// naming item ids; the daemon re-scans and refuses ids it does not recognize.
fn clean(
    mut groups: Vec<String>,
    roots: Vec<String>,
    min_age_days: Option<u64>,
    apply: bool,
) -> ExitCode {
    if groups.is_empty() {
        groups = ["system", "browser", "developer"]
            .map(String::from)
            .to_vec();
    }
    let params = json!({ "groups": groups, "roots": roots, "min_age_days": min_age_days });
    let items = match call("clean.scan", params.clone()) {
        Ok(items) => items,
        Err(error) => return finish(Err(error)),
    };
    let list = items.as_array().cloned().unwrap_or_default();
    if !apply {
        return finish(Ok(items));
    }
    let ids: Vec<Value> = list.iter().map(|i| i["id"].clone()).collect();
    if ids.is_empty() {
        eprintln!("nothing to clean");
        return ExitCode::SUCCESS;
    }
    let mut run = params;
    run["ids"] = Value::Array(ids);
    run["dry_run"] = Value::Bool(false);
    finish(call("clean.run", run))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn menubar(args: &[&str]) -> (&'static str, Value) {
        let mut argv = vec!["openwindow", "menubar"];
        argv.extend_from_slice(args);
        match Cli::try_parse_from(argv).unwrap().command {
            Command::Menubar { action } => menubar_request(action).unwrap(),
            _ => panic!("not a menubar command"),
        }
    }

    #[test]
    fn section_commands_default_to_hidden() {
        assert_eq!(
            menubar(&["show"]),
            ("menubar.show", json!({ "section": "hidden" }))
        );
        assert_eq!(
            menubar(&["toggle", "always-hidden"]),
            ("menubar.toggle", json!({ "section": "always_hidden" }))
        );
        assert_eq!(menubar(&["hide"]).0, "menubar.hide");
        assert_eq!(menubar(&["status"]), ("menubar.status", Value::Null));
    }

    #[test]
    fn items_and_search_map_their_arguments() {
        assert_eq!(menubar(&["items"]), ("menubar.items", json!({})));
        assert_eq!(
            menubar(&["items", "--section", "always-hidden", "--include-own"]),
            (
                "menubar.items",
                json!({ "section": "always_hidden", "include_own": true })
            )
        );
        assert_eq!(
            menubar(&["search", "wifi"]),
            ("menubar.search", json!({ "query": "wifi" }))
        );
    }

    #[test]
    fn move_and_click_map_ids_and_buttons() {
        assert_eq!(
            menubar(&["move", "10:20", "--section", "hidden", "--after", "10:30"]),
            (
                "menubar.move",
                json!({ "id": "10:20", "section": "hidden", "after": "10:30" })
            )
        );
        assert_eq!(
            menubar(&["click", "10:20", "--right"]),
            ("menubar.click", json!({ "id": "10:20", "button": "right" }))
        );
        assert_eq!(menubar(&["click", "10:20"]).1["button"], json!("left"));
        assert!(Cli::try_parse_from([
            "openwindow",
            "menubar",
            "move",
            "1:2",
            "--section",
            "hidden",
            "--before",
            "a",
            "--after",
            "b"
        ])
        .is_err());
    }

    #[test]
    fn bar_panel_icons_and_menus_map_to_their_methods() {
        assert_eq!(menubar(&["bar", "show"]), ("menubar.bar.show", Value::Null));
        assert_eq!(
            menubar(&["bar", "toggle", "--section", "hidden"]),
            ("menubar.bar.toggle", json!({ "section": "hidden" }))
        );
        assert_eq!(menubar(&["bar", "hide"]).0, "menubar.bar.hide");
        assert_eq!(menubar(&["search-panel"]).0, "menubar.search.show");
        assert_eq!(menubar(&["search-panel", "hide"]).0, "menubar.search.hide");
        assert_eq!(menubar(&["icons"]).0, "menubar.divider_icons.toggle");
        assert_eq!(menubar(&["app-menus"]).0, "menubar.app_menus.toggle");
    }

    #[test]
    fn settings_and_spacing_and_permissions() {
        assert_eq!(menubar(&["settings"]).0, "menubar.settings.get");
        assert_eq!(menubar(&["settings", "get"]).0, "menubar.settings.get");
        assert_eq!(
            menubar(&["settings", "set", r#"{"show_on_hover":true}"#]),
            ("menubar.settings.set", json!({ "show_on_hover": true }))
        );
        // Spacing restarts the user's apps, so the CLI previews unless --yes is passed.
        assert_eq!(
            menubar(&["spacing", "apply", "--spacing", "4", "--padding", "2"]),
            (
                "menubar.spacing.apply",
                json!({ "spacing": 4, "padding": 2, "dry_run": true })
            )
        );
        assert_eq!(
            menubar(&["spacing", "apply", "--spacing", "4", "--yes"]).1,
            json!({ "spacing": 4, "dry_run": false })
        );
        assert_eq!(menubar(&["spacing", "apply"]).1, json!({ "dry_run": true }));
        assert_eq!(
            menubar(&["spacing", "reset"]),
            ("menubar.spacing.reset", json!({ "dry_run": true }))
        );
        assert_eq!(
            menubar(&["spacing", "reset", "--yes"]).1,
            json!({ "dry_run": false })
        );
        assert_eq!(
            menubar(&["permissions", "screen-recording"]),
            (
                "menubar.permissions.request",
                json!({ "which": "screen_recording" })
            )
        );
    }

    #[test]
    fn settings_set_rejects_non_object_json() {
        for bad in ["nope", "[1]", "3"] {
            let action = MenubarAction::Settings {
                action: Some(MenubarSettingsAction::Set { json: bad.into() }),
            };
            assert!(menubar_request(action).is_err(), "{bad}");
        }
    }
}
