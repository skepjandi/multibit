use clap::{Parser, Subcommand, ValueEnum};
use interprocess::local_socket::{prelude::*, GenericFilePath, GenericNamespaced, Stream};
use multibit_core::{
    ipc::{endpoint, Endpoint},
    Request, Response,
};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::ExitCode;

mod eq;
mod mouse;
mod update;

#[derive(Parser)]
#[command(name = "multibit", version, about = "Control the multibit daemon")]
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
    /// Call any daemon method with JSON params, e.g. `multibit call downloads.list`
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
    /// Keyboard remapping (Karabiner-Elements style): simple modifications, complex rules,
    /// profiles. Remapping is off until `keyboard enable`.
    Keyboard {
        #[command(subcommand)]
        action: Option<KeyboardAction>,
    },
    /// Clipboard history
    Clipboard {
        #[command(subcommand)]
        action: Option<ClipboardAction>,
    },
    /// Mouse customization: smooth scrolling, button remaps, gestures, per-app profiles (macOS)
    Mouse {
        #[command(subcommand)]
        action: Option<mouse::MouseAction>,
    },
    /// System-wide equalizer (Equalizer APO file format): filters, graphic EQ, convolution, VST, loudness
    Eq {
        #[command(subcommand)]
        action: Option<eq::EqAction>,
    },
    /// Keep the machine awake: sessions, settings and automatic triggers
    Awake {
        #[command(subcommand)]
        action: Option<AwakeAction>,
    },
    /// OS permissions MultiBit needs: check, ask for, or open System Settings (macOS)
    Permissions {
        #[command(subcommand)]
        action: Option<PermissionsAction>,
    },
    /// First-run setup state (the app shows onboarding until it is completed)
    Setup {
        #[command(subcommand)]
        action: Option<SetupAction>,
    },
    /// Check for a newer release and install it (macOS app only; elsewhere check only)
    Update {
        #[command(subcommand)]
        action: Option<update::UpdateAction>,
    },
}

#[derive(Subcommand)]
enum PermissionsAction {
    /// State of every permission and which required ones are missing (default)
    Status,
    /// Show the system prompt for a permission, if the OS has not asked yet
    Request {
        /// Permission id from `permissions status`, e.g. accessibility
        id: String,
    },
    /// Open the System Settings page for a permission
    Open {
        /// Permission id from `permissions status`
        id: String,
    },
}

#[derive(Subcommand)]
enum SetupAction {
    /// Whether onboarding has been completed (default)
    Status,
    /// Mark onboarding completed
    Done,
    /// Show onboarding again the next time the app opens
    Reset,
}

fn permissions_request(action: PermissionsAction) -> (&'static str, Value) {
    match action {
        PermissionsAction::Status => ("permissions.status", Value::Null),
        PermissionsAction::Request { id } => ("permissions.request", json!({ "id": id })),
        PermissionsAction::Open { id } => ("permissions.open_settings", json!({ "id": id })),
    }
}

fn setup_request(action: SetupAction) -> (&'static str, Value) {
    match action {
        SetupAction::Status => ("setup.status", Value::Null),
        SetupAction::Done => ("setup.complete", Value::Null),
        SetupAction::Reset => ("setup.reset", Value::Null),
    }
}

#[derive(clap::Args, Default)]
struct SessionArgs {
    /// Keep awake for this long: <n>s, <n>m, <n>h or <n>d (e.g. 90m, 2h)
    #[arg(long = "for", value_name = "DURATION", conflicts_with_all = ["until", "while_app", "while_download"], value_parser = parse_duration_secs)]
    duration: Option<u64>,
    /// Keep awake until the next occurrence of this local time (HH:MM)
    #[arg(long, value_name = "HH:MM", conflicts_with_all = ["while_app", "while_download"], value_parser = parse_clock)]
    until: Option<String>,
    /// Keep awake while this app is running
    #[arg(long, value_name = "NAME", conflicts_with = "while_download")]
    while_app: Option<String>,
    /// Keep awake while a download is in progress (default directory: ~/Downloads)
    #[arg(long, value_name = "DIR", num_args = 0..=1)]
    while_download: Option<Option<String>>,
    /// Let the display sleep
    #[arg(long)]
    allow_display_sleep: bool,
    /// End the session when the battery is discharging at or below this percent
    #[arg(long, value_name = "PCT", value_parser = clap::value_parser!(u8).range(1..=99))]
    low_battery: Option<u8>,
}

#[derive(Subcommand)]
enum AwakeAction {
    /// Current state (default)
    Status,
    /// Start a session; no flags keeps the machine awake indefinitely
    Start(SessionArgs),
    /// End the manual session
    End,
    /// End the manual session if one runs, else start one (the default session without flags)
    Toggle(SessionArgs),
    /// Print the settings
    Settings,
    /// Change one setting: allow_display_sleep, screensaver_after_mins, end_on_low_battery_pct,
    /// start_on_launch, closed_display, show_remaining, clock_24h, icon_idle, icon_active
    Set {
        key: String,
        /// on/off for switches; a number, or off/none, for the nullable ones
        value: String,
    },
    /// List the triggers
    Triggers,
    /// Add, enable, disable or remove a trigger
    Trigger {
        #[command(subcommand)]
        action: TriggerAction,
    },
    /// What the machine looks like now (apps, volumes, Wi-Fi, devices, battery)
    Environment,
}

#[derive(Subcommand)]
enum TriggerAction {
    /// Keep awake while the conditions hold
    Add {
        name: String,
        /// Condition (repeatable), `!` negates: external_display, usb[:NAME], bluetooth[:NAME],
        /// app:NAME, frontmost:NAME, charging, battery>NN, battery<NN, ac, ip:ADDR, wifi:SSID,
        /// vpn[:NAME], headphones, audio:NAME, volume:NAME, cpu>NN[/SECS], downloading[:DIR]
        #[arg(
            long = "when",
            required = true,
            value_name = "CONDITION",
            allow_hyphen_values = true
        )]
        when: Vec<String>,
        /// Match when any condition holds instead of all
        #[arg(long)]
        any: bool,
        /// Let the display sleep while this trigger holds
        #[arg(long)]
        allow_display_sleep: bool,
    },
    /// Enable a trigger
    Enable {
        /// Trigger id (the `id` field of `awake triggers`, not its name)
        id: String,
    },
    /// Disable a trigger (it stays listed)
    Disable {
        /// Trigger id (the `id` field of `awake triggers`, not its name)
        id: String,
    },
    /// Delete a trigger
    Remove {
        /// Trigger id (the `id` field of `awake triggers`, not its name)
        id: String,
    },
}

#[derive(Subcommand)]
enum KeyboardAction {
    /// Running state, permission, warnings and the emergency-stop reminder (default)
    Status,
    /// Start intercepting keys (needs Accessibility / Input Monitoring)
    Enable,
    /// Stop intercepting keys and release everything held
    Disable,
    /// Re-read keyboard.json
    Reload,
    /// Print the whole configuration (Karabiner-compatible JSON)
    Config,
    /// Map one key to another: `keyboard map caps_lock left_control`
    Map {
        from: String,
        to: String,
        /// Key field of both keys: key_code, consumer_key_code, pointing_button, ...
        #[arg(long, default_value = "key_code")]
        field: String,
        /// Edit the Fn-function-keys list instead of simple modifications
        #[arg(long)]
        fn_keys: bool,
    },
    /// Remove a simple modification by its `from` key
    Unmap {
        from: String,
        #[arg(long, default_value = "key_code")]
        field: String,
        #[arg(long)]
        fn_keys: bool,
    },
    /// Simple modifications and Fn function keys of the selected profile
    Simple,
    /// Complex-modification rules
    Rules {
        #[command(subcommand)]
        action: Option<RulesAction>,
    },
    /// Profiles
    Profiles {
        #[command(subcommand)]
        action: Option<ProfilesAction>,
    },
    /// Key names for one field (key_code, consumer_key_code, ...)
    Keys {
        #[arg(default_value = "key_code")]
        field: String,
    },
    /// Variables set by rules
    Variables,
    /// Event viewer: record what is pressed and what it became
    Viewer {
        #[command(subcommand)]
        action: ViewerAction,
    },
    /// Dry-run the rules against scripted events without touching the keyboard.
    /// EVENTS is a JSON array: [{"key_code":"caps_lock","down":true,"at":0}, ...]
    Simulate {
        events: String,
        /// Keep ticking timers until this many milliseconds
        #[arg(long)]
        until_ms: Option<u64>,
        /// Pretend this bundle id is the frontmost application
        #[arg(long)]
        app: Option<String>,
    },
}

#[derive(Subcommand)]
enum RulesAction {
    List,
    /// Print one rule's JSON
    Get {
        index: usize,
    },
    /// Add a rule from a JSON object (`{"description":..,"manipulators":[..]}`)
    Add {
        json: String,
    },
    Remove {
        index: usize,
    },
    Enable {
        index: usize,
    },
    Disable {
        index: usize,
    },
    /// Move a rule (rules earlier in the list win)
    Move {
        from: usize,
        to: usize,
    },
    /// Import a Karabiner rule set from a file or an https URL
    Import {
        source: String,
    },
}

#[derive(Subcommand)]
enum ProfilesAction {
    List,
    Select {
        name: String,
    },
    Add {
        name: String,
        /// Copy this profile's rules
        #[arg(long)]
        copy_from: Option<String>,
    },
    Rename {
        name: String,
        new_name: String,
    },
    Remove {
        name: String,
    },
}

#[derive(Subcommand)]
enum ViewerAction {
    /// Start recording (typed text is recorded while on)
    On,
    Off,
    /// Recorded events newer than SEQ
    Events {
        #[arg(long, default_value_t = 0)]
        since: u64,
    },
    Clear,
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
        /// Include MultiBit's own control items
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
    /// e.g. `multibit menubar settings set '{"show_on_hover": true}'`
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

/// `90m`, `2h`, `3600s`, `1d` to seconds. A bare number is ambiguous, so it is rejected.
fn parse_duration_secs(text: &str) -> Result<u64, String> {
    let bad = || format!("`{text}` is not a duration; use <n>s, <n>m, <n>h or <n>d, e.g. 90m");
    let unit = text.chars().last().ok_or_else(bad)?;
    let factor: u64 = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        'd' => 86400,
        _ => return Err(bad()),
    };
    let count: u64 = text[..text.len() - 1].parse().map_err(|_| bad())?;
    match count.checked_mul(factor) {
        Some(secs) if secs > 0 => Ok(secs),
        _ => Err(bad()),
    }
}

/// `H:MM` or `HH:MM` to a zero-padded `HH:MM`.
fn parse_clock(text: &str) -> Result<String, String> {
    let bad = || format!("`{text}` is not a time; use HH:MM, e.g. 17:30");
    let (h, m) = text.split_once(':').ok_or_else(bad)?;
    let all_digits = |part: &str, max_len: usize| {
        !part.is_empty() && part.len() <= max_len && part.bytes().all(|b| b.is_ascii_digit())
    };
    if !all_digits(h, 2) || !all_digits(m, 2) || m.len() != 2 {
        return Err(bad());
    }
    let (h, m): (u8, u8) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
    if h > 23 || m > 59 {
        return Err(bad());
    }
    Ok(format!("{h:02}:{m:02}"))
}

/// The `SessionSpec` for the flags, or `None` when none were given.
fn session_spec(args: &SessionArgs) -> Option<Value> {
    let mut spec = if let Some(seconds) = args.duration {
        json!({ "mode": "duration", "seconds": seconds })
    } else if let Some(time) = &args.until {
        json!({ "mode": "until", "local_time": time })
    } else if let Some(app) = &args.while_app {
        json!({ "mode": "while_app", "app": app })
    } else if let Some(dir) = &args.while_download {
        match dir {
            Some(dir) => json!({ "mode": "while_download", "dir": dir }),
            None => json!({ "mode": "while_download" }),
        }
    } else if args.allow_display_sleep || args.low_battery.is_some() {
        json!({ "mode": "indefinite" })
    } else {
        return None;
    };
    if args.allow_display_sleep {
        spec["allow_display_sleep"] = Value::Bool(true);
    }
    if let Some(pct) = args.low_battery {
        spec["end_on_low_battery_pct"] = json!(pct);
    }
    Some(spec)
}

fn parse_switch(value: &str) -> Result<Value, String> {
    match value.to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Ok(Value::Bool(true)),
        "off" | "false" | "no" | "0" => Ok(Value::Bool(false)),
        _ => Err(format!("`{value}` is not on or off")),
    }
}

fn parse_nullable_int(value: &str, min: u64, max: u64) -> Result<Value, String> {
    if matches!(value.to_ascii_lowercase().as_str(), "off" | "none" | "null") {
        return Ok(Value::Null);
    }
    match value.parse::<u64>() {
        Ok(n) if (min..=max).contains(&n) => Ok(json!(n)),
        _ => Err(format!("`{value}` must be {min}..={max}, or off")),
    }
}

/// The partial `Settings` object for `awake.settings.set KEY VALUE`.
fn settings_patch(key: &str, value: &str) -> Result<Value, String> {
    let parsed = match key {
        "allow_display_sleep"
        | "start_on_launch"
        | "closed_display"
        | "show_remaining"
        | "clock_24h" => parse_switch(value)?,
        "screensaver_after_mins" => parse_nullable_int(value, 1, 240)?,
        "end_on_low_battery_pct" => parse_nullable_int(value, 1, 99)?,
        "icon_idle" | "icon_active" => match value {
            "off" | "none" => Value::Null,
            path => json!(path),
        },
        _ => return Err(format!("unknown setting `{key}`")),
    };
    Ok(json!({ key: parsed }))
}

fn parse_percent(text: &str, what: &str) -> Result<u64, String> {
    match text.parse::<u64>() {
        Ok(n) if n <= 100 => Ok(n),
        _ => Err(format!("{what}: `{text}` must be 0..=100")),
    }
}

fn required<'a>(arg: Option<&'a str>, kind: &str) -> Result<&'a str, String> {
    match arg {
        Some(value) if !value.is_empty() => Ok(value),
        _ => Err(format!("{kind} needs a value, e.g. {kind}:NAME")),
    }
}

/// One `--when` value as a `Condition`.
fn parse_condition(text: &str) -> Result<Value, String> {
    let (negate, body) = match text.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let split = body.find([':', '<', '>']).unwrap_or(body.len());
    let (head, rest) = body.split_at(split);
    let op = rest.chars().next();
    let arg = rest.get(1..).filter(|_| op.is_some());
    let named = |kind: &str, field: &str| -> Result<Value, String> {
        Ok(json!({ "type": kind, field: required(arg, head)? }))
    };
    let optional = |kind: &str, field: &str| match arg {
        Some(value) if !value.is_empty() => json!({ "type": kind, field: value }),
        _ => json!({ "type": kind }),
    };
    let bare = |kind: &str| -> Result<Value, String> {
        match op {
            None => Ok(json!({ "type": kind })),
            Some(_) => Err(format!("{head} takes no value")),
        }
    };
    let mut condition = match (head, op) {
        ("external_display", _) => bare("external_display")?,
        ("usb", _) => optional("usb_device", "name"),
        ("bluetooth", _) => optional("bluetooth_device", "name"),
        ("app", Some(':')) => named("app_running", "app")?,
        ("frontmost", Some(':')) => named("app_frontmost", "app")?,
        ("charging", _) => bare("battery_charging")?,
        ("ac", _) => bare("ac_power")?,
        ("battery", Some('>')) => json!({
            "type": "battery_level",
            "above": parse_percent(arg.unwrap_or_default(), "battery")?
        }),
        ("battery", Some('<')) => json!({
            "type": "battery_level",
            "below": parse_percent(arg.unwrap_or_default(), "battery")?
        }),
        ("ip", Some(':')) => named("ip_address", "address")?,
        ("wifi", Some(':')) => named("wifi", "ssid")?,
        ("vpn", _) => optional("vpn", "name"),
        ("headphones", _) => match op {
            None => json!({ "type": "audio_output", "headphones": true }),
            Some(_) => return Err("headphones takes no value".into()),
        },
        ("audio", Some(':')) => named("audio_output", "name")?,
        ("volume", Some(':')) => named("volume_mounted", "volume")?,
        ("cpu", Some('>')) => {
            let (above, secs) = match arg.unwrap_or_default().split_once('/') {
                Some((above, secs)) => (above, Some(secs)),
                None => (arg.unwrap_or_default(), None),
            };
            let above = match above.parse::<u64>() {
                Ok(n) if (1..=100).contains(&n) => n,
                _ => return Err(format!("cpu: `{above}` must be 1..=100")),
            };
            let mut cpu = json!({ "type": "cpu_usage", "above": above });
            if let Some(secs) = secs {
                match secs.parse::<u64>() {
                    Ok(n) if n <= 3600 => cpu["for_secs"] = json!(n),
                    _ => return Err(format!("cpu: `{secs}` seconds must be 0..=3600")),
                }
            }
            cpu
        }
        ("downloading", _) => optional("downloading", "dir"),
        _ => return Err(format!("unknown condition `{text}`")),
    };
    if negate {
        condition["negate"] = Value::Bool(true);
    }
    Ok(condition)
}

/// Trigger ids may be numbers or strings; send what the user typed in its natural JSON type.
fn trigger_id(id: &str) -> Value {
    id.parse::<u64>().map_or_else(|_| json!(id), |n| json!(n))
}

fn awake_request(action: AwakeAction) -> Result<(&'static str, Value), String> {
    Ok(match action {
        AwakeAction::Status => ("awake.status", Value::Null),
        AwakeAction::Start(args) => (
            "awake.start",
            session_spec(&args).unwrap_or_else(|| json!({ "mode": "indefinite" })),
        ),
        AwakeAction::End => ("awake.end", Value::Null),
        AwakeAction::Toggle(args) => ("awake.toggle", session_spec(&args).unwrap_or(Value::Null)),
        AwakeAction::Settings => ("awake.settings.get", Value::Null),
        AwakeAction::Set { key, value } => ("awake.settings.set", settings_patch(&key, &value)?),
        AwakeAction::Triggers => ("awake.triggers.list", Value::Null),
        AwakeAction::Environment => ("awake.environment", Value::Null),
        AwakeAction::Trigger { action } => match action {
            TriggerAction::Add {
                name,
                when,
                any,
                allow_display_sleep,
            } => {
                let conditions = when
                    .iter()
                    .map(|text| parse_condition(text))
                    .collect::<Result<Vec<_>, _>>()?;
                let mut params = json!({
                    "name": name,
                    "conditions": conditions,
                    "match": if any { "any" } else { "all" },
                });
                if allow_display_sleep {
                    params["allow_display_sleep"] = Value::Bool(true);
                }
                ("awake.triggers.add", params)
            }
            TriggerAction::Enable { id } => (
                "awake.triggers.update",
                json!({ "id": trigger_id(&id), "enabled": true }),
            ),
            TriggerAction::Disable { id } => (
                "awake.triggers.update",
                json!({ "id": trigger_id(&id), "enabled": false }),
            ),
            TriggerAction::Remove { id } => {
                ("awake.triggers.remove", json!({ "id": trigger_id(&id) }))
            }
        },
    })
}

fn call(method: &str, params: Value) -> Result<Value, String> {
    let name = match endpoint() {
        Endpoint::Path(path) => path.to_fs_name::<GenericFilePath>(),
        Endpoint::Namespaced(name) => name.to_ns_name::<GenericNamespaced>(),
    }
    .map_err(|e| e.to_string())?;
    let stream = Stream::connect(name)
        .map_err(|e| format!("cannot reach multibitd (is it running?): {e}"))?;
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

fn key_object(field: &str, name: &str) -> Value {
    json!({ field: name })
}

fn keyboard_request(action: Option<KeyboardAction>) -> Result<(&'static str, Value), String> {
    use KeyboardAction as K;
    Ok(match action.unwrap_or(K::Status) {
        K::Status => ("keyboard.status", Value::Null),
        K::Enable => ("keyboard.enable", json!({ "enabled": true })),
        K::Disable => ("keyboard.enable", json!({ "enabled": false })),
        K::Reload => ("keyboard.reload", Value::Null),
        K::Config => ("keyboard.config.get", Value::Null),
        K::Map {
            from,
            to,
            field,
            fn_keys,
        } => (
            "keyboard.simple.set",
            json!({
                "list": if fn_keys { "fn_function_keys" } else { "simple_modifications" },
                "from": key_object(&field, &from),
                "to": [key_object(&field, &to)],
            }),
        ),
        K::Unmap {
            from,
            field,
            fn_keys,
        } => (
            "keyboard.simple.remove",
            json!({
                "list": if fn_keys { "fn_function_keys" } else { "simple_modifications" },
                "from": key_object(&field, &from),
            }),
        ),
        K::Simple => ("keyboard.simple.list", Value::Null),
        K::Rules { action } => match action.unwrap_or(RulesAction::List) {
            RulesAction::List => ("keyboard.rules.list", Value::Null),
            RulesAction::Get { index } => ("keyboard.rules.get", json!({ "index": index })),
            RulesAction::Add { json } => (
                "keyboard.rules.add",
                json!({ "rule": serde_json::from_str::<Value>(&json)
                    .map_err(|e| format!("the rule is not valid JSON: {e}"))? }),
            ),
            RulesAction::Remove { index } => ("keyboard.rules.remove", json!({ "index": index })),
            RulesAction::Enable { index } => (
                "keyboard.rules.set_enabled",
                json!({ "index": index, "enabled": true }),
            ),
            RulesAction::Disable { index } => (
                "keyboard.rules.set_enabled",
                json!({ "index": index, "enabled": false }),
            ),
            RulesAction::Move { from, to } => {
                ("keyboard.rules.move", json!({ "from": from, "to": to }))
            }
            RulesAction::Import { source } if source.starts_with("https://") => {
                ("keyboard.rules.import", json!({ "url": source }))
            }
            RulesAction::Import { source } => {
                // The daemon reads the file; it needs an absolute path.
                let path = std::fs::canonicalize(&source)
                    .map_err(|e| format!("cannot open {source}: {e}"))?;
                ("keyboard.rules.import", json!({ "path": path }))
            }
        },
        K::Profiles { action } => match action.unwrap_or(ProfilesAction::List) {
            ProfilesAction::List => ("keyboard.profiles.list", Value::Null),
            ProfilesAction::Select { name } => {
                ("keyboard.profiles.select", json!({ "name": name }))
            }
            ProfilesAction::Add { name, copy_from } => (
                "keyboard.profiles.add",
                json!({ "name": name, "copy_from": copy_from }),
            ),
            ProfilesAction::Rename { name, new_name } => (
                "keyboard.profiles.rename",
                json!({ "name": name, "new_name": new_name }),
            ),
            ProfilesAction::Remove { name } => {
                ("keyboard.profiles.remove", json!({ "name": name }))
            }
        },
        K::Keys { field } => ("keyboard.keys.list", json!({ "field": field })),
        K::Variables => ("keyboard.variables.get", Value::Null),
        K::Viewer { action } => match action {
            ViewerAction::On => ("keyboard.viewer.enable", json!({ "enabled": true })),
            ViewerAction::Off => ("keyboard.viewer.enable", json!({ "enabled": false })),
            ViewerAction::Events { since } => ("keyboard.viewer.events", json!({ "since": since })),
            ViewerAction::Clear => ("keyboard.viewer.clear", Value::Null),
        },
        K::Simulate {
            events,
            until_ms,
            app,
        } => (
            "keyboard.simulate",
            json!({
                "events": serde_json::from_str::<Value>(&events)
                    .map_err(|e| format!("EVENTS is not valid JSON: {e}"))?,
                "until_ms": until_ms,
                "frontmost_application": app,
            }),
        ),
    })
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
        Command::Keyboard { action } => match keyboard_request(action) {
            Ok(request) => request,
            Err(message) => {
                eprintln!("error: {message}");
                return ExitCode::FAILURE;
            }
        },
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
        Command::Awake { action } => match awake_request(action.unwrap_or(AwakeAction::Status)) {
            Ok(request) => request,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::FAILURE;
            }
        },
        Command::Permissions { action } => {
            permissions_request(action.unwrap_or(PermissionsAction::Status))
        }
        Command::Setup { action } => setup_request(action.unwrap_or(SetupAction::Status)),
        Command::Update { action } => {
            let action = action.unwrap_or(update::UpdateAction::Status);
            return finish(update::run(action, &call));
        }
        Command::Mouse { action } => {
            let action = action.unwrap_or(mouse::MouseAction::Status);
            return finish(mouse::run(action, &call));
        }
        Command::Eq { action } => {
            let action = action.unwrap_or(eq::EqAction::Status);
            return match eq::run(action, &call) {
                Ok(eq::Output::Json(value)) => finish(Ok(value)),
                Ok(eq::Output::Text(text)) => {
                    print!("{text}");
                    ExitCode::SUCCESS
                }
                Err(error) => finish(Err(error)),
            };
        }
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
        let mut argv = vec!["multibit", "menubar"];
        argv.extend_from_slice(args);
        match Cli::try_parse_from(argv).unwrap().command {
            Command::Menubar { action } => menubar_request(action).unwrap(),
            _ => panic!("not a menubar command"),
        }
    }

    #[test]
    fn permissions_and_setup_commands_map_to_methods() {
        let parse = |args: &[&str]| {
            let mut argv = vec!["multibit"];
            argv.extend_from_slice(args);
            Cli::try_parse_from(argv).unwrap().command
        };
        match parse(&["permissions", "request", "accessibility"]) {
            Command::Permissions {
                action: Some(action),
            } => assert_eq!(
                permissions_request(action),
                ("permissions.request", json!({ "id": "accessibility" }))
            ),
            _ => panic!("not a permissions command"),
        }
        match parse(&["permissions", "open", "microphone"]) {
            Command::Permissions {
                action: Some(action),
            } => assert_eq!(
                permissions_request(action),
                ("permissions.open_settings", json!({ "id": "microphone" }))
            ),
            _ => panic!("not a permissions command"),
        }
        match parse(&["setup", "reset"]) {
            Command::Setup {
                action: Some(action),
            } => assert_eq!(setup_request(action), ("setup.reset", Value::Null)),
            _ => panic!("not a setup command"),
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
            "multibit",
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

    fn awake(args: &[&str]) -> Result<(&'static str, Value), String> {
        let mut argv = vec!["multibit", "awake"];
        argv.extend_from_slice(args);
        match Cli::try_parse_from(argv)
            .map_err(|e| e.to_string())?
            .command
        {
            Command::Awake { action } => awake_request(action.unwrap_or(AwakeAction::Status)),
            _ => panic!("not an awake command"),
        }
    }

    #[test]
    fn durations_need_a_unit_and_a_positive_count() {
        assert_eq!(parse_duration_secs("3600s"), Ok(3600));
        assert_eq!(parse_duration_secs("90m"), Ok(5400));
        assert_eq!(parse_duration_secs("2h"), Ok(7200));
        assert_eq!(parse_duration_secs("1d"), Ok(86400));
        for bad in [
            "",
            "90",
            "m",
            "0m",
            "-5m",
            "1.5h",
            "2w",
            "99999999999999999999s",
            "18446744073709551615d",
        ] {
            assert!(parse_duration_secs(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn clock_times_are_validated_and_padded() {
        assert_eq!(parse_clock("17:30"), Ok("17:30".into()));
        assert_eq!(parse_clock("7:05"), Ok("07:05".into()));
        for bad in ["24:00", "12:60", "1730", "12:5", "a:bc", ":30", "12:"] {
            assert!(parse_clock(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn awake_defaults_to_status_and_start_to_indefinite() {
        assert_eq!(awake(&[]).unwrap(), ("awake.status", Value::Null));
        assert_eq!(
            awake(&["start"]).unwrap(),
            ("awake.start", json!({ "mode": "indefinite" }))
        );
        assert_eq!(awake(&["end"]).unwrap().0, "awake.end");
        assert_eq!(awake(&["environment"]).unwrap().0, "awake.environment");
        assert_eq!(awake(&["triggers"]).unwrap().0, "awake.triggers.list");
        assert_eq!(awake(&["settings"]).unwrap().0, "awake.settings.get");
    }

    #[test]
    fn start_builds_each_session_mode() {
        assert_eq!(
            awake(&["start", "--for", "90m"]).unwrap().1,
            json!({ "mode": "duration", "seconds": 5400 })
        );
        assert_eq!(
            awake(&["start", "--until", "7:30"]).unwrap().1,
            json!({ "mode": "until", "local_time": "07:30" })
        );
        assert_eq!(
            awake(&["start", "--while-app", "Xcode"]).unwrap().1,
            json!({ "mode": "while_app", "app": "Xcode" })
        );
        assert_eq!(
            awake(&["start", "--while-download"]).unwrap().1,
            json!({ "mode": "while_download" })
        );
        assert_eq!(
            awake(&["start", "--while-download", "/tmp/dl"]).unwrap().1,
            json!({ "mode": "while_download", "dir": "/tmp/dl" })
        );
    }

    #[test]
    fn start_modifiers_apply_to_any_mode() {
        assert_eq!(
            awake(&[
                "start",
                "--for",
                "1h",
                "--allow-display-sleep",
                "--low-battery",
                "20"
            ])
            .unwrap()
            .1,
            json!({
                "mode": "duration",
                "seconds": 3600,
                "allow_display_sleep": true,
                "end_on_low_battery_pct": 20
            })
        );
        assert_eq!(
            awake(&["start", "--allow-display-sleep"]).unwrap().1,
            json!({ "mode": "indefinite", "allow_display_sleep": true })
        );
        assert!(awake(&["start", "--low-battery", "0"]).is_err());
        assert!(awake(&["start", "--for", "1h", "--until", "17:30"]).is_err());
    }

    #[test]
    fn toggle_without_flags_uses_the_default_session() {
        assert_eq!(awake(&["toggle"]).unwrap(), ("awake.toggle", Value::Null));
        assert_eq!(
            awake(&["toggle", "--for", "2h"]).unwrap().1,
            json!({ "mode": "duration", "seconds": 7200 })
        );
    }

    #[test]
    fn set_builds_partial_settings() {
        assert_eq!(
            awake(&["set", "allow_display_sleep", "on"]).unwrap(),
            ("awake.settings.set", json!({ "allow_display_sleep": true }))
        );
        assert_eq!(
            awake(&["set", "clock_24h", "off"]).unwrap().1,
            json!({ "clock_24h": false })
        );
        assert_eq!(
            awake(&["set", "screensaver_after_mins", "15"]).unwrap().1,
            json!({ "screensaver_after_mins": 15 })
        );
        assert_eq!(
            awake(&["set", "end_on_low_battery_pct", "none"]).unwrap().1,
            json!({ "end_on_low_battery_pct": null })
        );
        assert_eq!(
            awake(&["set", "icon_active", "/tmp/a.png"]).unwrap().1,
            json!({ "icon_active": "/tmp/a.png" })
        );
        for (key, value) in [
            ("screensaver_after_mins", "0"),
            ("screensaver_after_mins", "241"),
            ("end_on_low_battery_pct", "100"),
            ("closed_display", "maybe"),
            ("drive_alive", "on"),
        ] {
            assert!(awake(&["set", key, value]).is_err(), "{key} {value}");
        }
    }

    #[test]
    fn when_parses_every_condition_type() {
        let cases = [
            ("external_display", json!({ "type": "external_display" })),
            ("usb", json!({ "type": "usb_device" })),
            (
                "usb:Keyboard",
                json!({ "type": "usb_device", "name": "Keyboard" }),
            ),
            (
                "bluetooth:AirPods",
                json!({ "type": "bluetooth_device", "name": "AirPods" }),
            ),
            (
                "app:Xcode",
                json!({ "type": "app_running", "app": "Xcode" }),
            ),
            (
                "frontmost:Zoom",
                json!({ "type": "app_frontmost", "app": "Zoom" }),
            ),
            ("charging", json!({ "type": "battery_charging" })),
            (
                "battery>80",
                json!({ "type": "battery_level", "above": 80 }),
            ),
            (
                "battery<20",
                json!({ "type": "battery_level", "below": 20 }),
            ),
            ("ac", json!({ "type": "ac_power" })),
            (
                "ip:fe80::1",
                json!({ "type": "ip_address", "address": "fe80::1" }),
            ),
            (
                "ip:10.0.0.*",
                json!({ "type": "ip_address", "address": "10.0.0.*" }),
            ),
            (
                "wifi:Home Net",
                json!({ "type": "wifi", "ssid": "Home Net" }),
            ),
            ("vpn", json!({ "type": "vpn" })),
            ("vpn:Work", json!({ "type": "vpn", "name": "Work" })),
            (
                "headphones",
                json!({ "type": "audio_output", "headphones": true }),
            ),
            (
                "audio:HDMI",
                json!({ "type": "audio_output", "name": "HDMI" }),
            ),
            (
                "volume:Backup",
                json!({ "type": "volume_mounted", "volume": "Backup" }),
            ),
            ("cpu>70", json!({ "type": "cpu_usage", "above": 70 })),
            (
                "cpu>70/120",
                json!({ "type": "cpu_usage", "above": 70, "for_secs": 120 }),
            ),
            ("downloading", json!({ "type": "downloading" })),
            (
                "downloading:C:\\dl",
                json!({ "type": "downloading", "dir": "C:\\dl" }),
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(parse_condition(text).unwrap(), expected, "{text}");
        }
    }

    #[test]
    fn when_negation_and_errors() {
        assert_eq!(
            parse_condition("!app:Zoom").unwrap(),
            json!({ "type": "app_running", "app": "Zoom", "negate": true })
        );
        assert_eq!(
            parse_condition("!ac").unwrap(),
            json!({ "type": "ac_power", "negate": true })
        );
        for bad in [
            "",
            "app",
            "app:",
            "wifi",
            "battery",
            "battery>101",
            "battery:5",
            "cpu>0",
            "cpu>5/9999",
            "cpu<5",
            "ac:1",
            "headphones:x",
            "nonsense",
            "!",
        ] {
            assert!(parse_condition(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn trigger_add_and_edit_requests() {
        assert_eq!(
            awake(&[
                "trigger",
                "add",
                "Dock",
                "--when",
                "external_display",
                "--when",
                "!battery<20",
                "--any",
                "--allow-display-sleep",
            ])
            .unwrap(),
            (
                "awake.triggers.add",
                json!({
                    "name": "Dock",
                    "match": "any",
                    "allow_display_sleep": true,
                    "conditions": [
                        { "type": "external_display" },
                        { "type": "battery_level", "below": 20, "negate": true }
                    ]
                })
            )
        );
        assert_eq!(
            awake(&["trigger", "add", "X", "--when", "ac"]).unwrap().1,
            json!({ "name": "X", "match": "all", "conditions": [{ "type": "ac_power" }] })
        );
        assert!(awake(&["trigger", "add", "X"]).is_err());
        assert!(awake(&["trigger", "add", "X", "--when", "bogus"]).is_err());
        assert_eq!(
            awake(&["trigger", "enable", "3"]).unwrap(),
            ("awake.triggers.update", json!({ "id": 3, "enabled": true }))
        );
        assert_eq!(
            awake(&["trigger", "disable", "t-7"]).unwrap().1,
            json!({ "id": "t-7", "enabled": false })
        );
        assert_eq!(
            awake(&["trigger", "remove", "3"]).unwrap(),
            ("awake.triggers.remove", json!({ "id": 3 }))
        );
    }
}
