# Awake

Keep-awake sessions and automatic triggers, covering the feature set of [Amphetamine](https://amphetamine.macupdate.com/) (macOS, closed source) on all three OSes. Nothing of Amphetamine is copied; this is built from the public feature list. Code: `crates/openwindow-awake` (logic), `crates/openwindow-core/src/modules/awake.rs` (`Module` glue), `ui/qml/Awake.qml` and the tray menu, `openwindow awake` in the CLI.

## Concepts

- **Manual session:** started by the user (`awake.start`): indefinitely, for a duration, until a clock time, while an app runs, or while a download is in progress.
- **Trigger:** a stored rule (`awake.triggers.*`) made of conditions; while it matches, the machine is kept awake. Triggers need no session.
- The machine is kept awake while a manual session **or** any trigger is active. The display is kept awake too unless `allow_display_sleep` is set (setting, or per trigger).
- State lives in the daemon, so sessions end when the daemon stops (assertions are released on exit). Sessions are not persisted, settings and triggers are.

## Platform mechanism

| OS | Keep awake | Allow display to sleep | Closed-display mode |
|----|-----------|------------------------|---------------------|
| macOS | IOKit power assertions (`PreventUserIdleSystemSleep`, plus `PreventUserIdleDisplaySleep` unless display sleep is allowed) | system assertion only | `pmset -a disablesleep 1`, which needs root; without it `closed_display_error` says so |
| Windows | `SetThreadExecutionState` from one dedicated thread (`ES_SYSTEM_REQUIRED`, plus `ES_DISPLAY_REQUIRED`) | system flag only | unsupported |
| Linux | `systemd-inhibit` child process (`sleep:idle`, plus `handle-lid-switch` for closed-display mode) | `sleep` only | `handle-lid-switch` inhibitor |

When no mechanism exists, `awake.status.backend_error` says why and `awake.start` fails with the same text; nothing pretends to be awake.

## Protocol

Params are JSON objects; unknown keys are rejected by name. Times are Unix milliseconds.

| Method | Params | Result |
|--------|--------|--------|
| `awake.status` | none | `Status` |
| `awake.start` | `SessionSpec` (default: `settings.default_session`) | `Status`; replaces a running manual session |
| `awake.end` | none | `Status` (no-op when idle) |
| `awake.toggle` | `SessionSpec?` | `Status`; ends the manual session if one runs, else starts one. Meant for hotkeys |
| `awake.settings.get` | none | `Settings` |
| `awake.settings.set` | partial `Settings` (deep-merged) | `Settings` after applying |
| `awake.triggers.list` | none | `Trigger[]` with live `active` and `error` |
| `awake.triggers.add` | `{ name, conditions, match?, enabled?, allow_display_sleep? }` | `Trigger` |
| `awake.triggers.update` | `{ id, ...any trigger field }` | `Trigger` |
| `awake.triggers.remove` | `{ id }` | `{ id, removed: true }` |
| `awake.environment` | none | what the machine looks like now (apps, volumes, Wi-Fi, devices, displays, audio, battery), for pickers |

Errors are plain strings: `unknown trigger <id>`, `app not running: <app>`, `params.seconds must be 1..=2592000`.

### SessionSpec

```
{ "mode": "indefinite" }
{ "mode": "duration", "seconds": 3600 }
{ "mode": "until", "until_ms": 1764000000000 }        // or "local_time": "17:30" (next occurrence, daemon's local time zone)
{ "mode": "while_app", "app": "Xcode" }               // ends when the app quits; error if it is not running
{ "mode": "while_download", "dir": "/path"? }          // default ~/Downloads; ends 30 s after the last partial file stops changing
```

Any spec may add `allow_display_sleep?: bool` (default from settings) and `end_on_low_battery_pct?: 1..=99` (default from settings).

### Status

```
{ supported, backend_error,
  active,                                   // manual session or any trigger holds the machine awake
  manual: null | { spec, started_ms, ends_ms|null, remaining_secs|null },
  triggers_active: [id],
  display_awake,                            // display is being kept on (not allowed to sleep)
  closed_display: { requested, active, error },
  screensaver: { enabled, idle_secs|null, launched, error },
  drive_alive: { enabled, last_ms|null, error },
  last_end: null | { reason: "user"|"expired"|"app_exited"|"download_finished"|"low_battery", at_ms, detail? },
  settings_error,                           // corrupt awake.json was moved aside
  now_ms }
```

### Settings (persisted in `<data dir>/awake.json`)

```
{ allow_display_sleep: false,
  screensaver_after_mins: null | 1..=240,   // let the screen saver start after this much input idle time while awake
  end_on_low_battery_pct: null | 1..=99,    // end everything while discharging at or below this level
  start_on_launch: false,                   // start default_session when the daemon starts
  default_session: SessionSpec,
  quick_durations_secs: [900, 1800, 3600, 7200, 14400, 28800],
  closed_display: false,                    // keep running with the lid closed (see table)
  drive_alive: { enabled: false, volumes: [], interval_secs: 60 },   // volumes: mount paths; 5..=3600
  show_remaining: true, clock_24h: true,    // display preferences consumed by the UI and tray
  icon_idle: null, icon_active: null }      // optional PNG paths for the tray icon
```

`drive_alive` writes and removes a tiny hidden file (`.openwindow-drive-alive`) on each volume every `interval_secs` while awake so external drives do not spin down.

### Trigger

```
{ id, name, enabled, match: "all"|"any", conditions: [Condition], allow_display_sleep: null|bool,
  active, error }                           // active and error are output only
```

A trigger with no conditions is rejected. `error` carries a probe limitation such as `wifi: not supported on this OS`; a condition that cannot be evaluated counts as not met.

### Condition

Every condition accepts `negate?: bool`.

| `type` | Params | Met while |
|--------|--------|-----------|
| `external_display` | none | a non-built-in display is attached |
| `usb_device` | `name?` | a USB device (name contains `name`, case-insensitive; any if omitted) is attached |
| `bluetooth_device` | `name?` | a matching Bluetooth device is connected |
| `app_running` | `app` | a process or application with that name is running (case-insensitive, `.app` suffix ignored) |
| `app_frontmost` | `app` | that app owns the frontmost window |
| `battery_charging` | none | the battery is charging |
| `battery_level` | `above?`, `below?` (0-100, at least one) | percent >= `above` and <= `below` |
| `ac_power` | none | the AC adapter is connected |
| `ip_address` | `address` (exact, or prefix ending in `*`) | an interface has that address |
| `wifi` | `ssid` | joined to that Wi-Fi network |
| `vpn` | `name?` | a VPN service (matching `name`) is connected |
| `audio_output` | `headphones?: bool`, `name?` | an output matches: headphones, or name contains `name`; with neither, any output that is not built-in speakers |
| `volume_mounted` | `volume` (name or mount path) | that volume is mounted |
| `cpu_usage` | `above` (1-100), `for_secs?` (0-3600, default 0) | CPU >= `above` percent for at least `for_secs` |
| `downloading` | `dir?` | a partial-download file (`.crdownload`, `.part`, `.download`, `.partial`, `.opdownload`) changed in the last 30 s |

## Not covered

- **AppleScript.** The daemon is not a scriptable Cocoa app. The same control is available from the CLI (`openwindow awake ...`, usable from shell and AppleScript's `do shell script`), the socket protocol above, and global hotkeys bound to any `awake.*` method in `config.toml`, for example `"alt+shift+a" = { method = "awake.toggle" }`. No hotkey is bound by default.
- **Launch at login** of the app is a packaging concern, not an `awake.*` setting. `start_on_launch` starts a session whenever the daemon starts.
- Screen saver launch and closed-display mode are per-OS; see the table above and `awake.status` for what the current machine supports.

## Probes

Trigger conditions read the machine through `crates/openwindow-awake/src/probe/`, only the parts an enabled trigger or the running session needs. Fast ones (apps, battery, CPU, addresses, volumes, partial downloads) are read every second; slow ones (displays, USB, Bluetooth, Wi-Fi, VPN, audio) are cached for 10 s. A probe the OS cannot answer is reported as `unsupported` with a reason (`awake.environment.unsupported`, `awake.triggers.list[].error`) and its condition counts as not met, even when negated.

| Field | macOS | Linux | Windows |
|-------|-------|-------|---------|
| Apps, CPU, addresses, volumes | `sysinfo` | `sysinfo` | `sysinfo` |
| Frontmost app | `lsappinfo` | first on-screen window of the window backend | first on-screen window |
| Battery, AC | `pmset -g batt` | `/sys/class/power_supply` | `GetSystemPowerStatus` |
| External displays | `system_profiler SPDisplaysDataType` | `/sys/class/drm` connectors | `GetSystemMetrics(SM_CMONITORS)` (heuristic) |
| USB | `system_profiler SPUSBDataType` | `/sys/bus/usb/devices` | unsupported |
| Bluetooth | `system_profiler SPBluetoothDataType` | `bluetoothctl` | unsupported |
| Wi-Fi name | `networksetup`; **unsupported since macOS 14** (name hidden without Location Services) when joined | `nmcli`, `iwgetid` | `netsh wlan show interfaces` |
| VPN | `scutil --nc list` | `nmcli`, `tun*`/`wg*`/`ppp*` interfaces | `rasdial`, `netsh interface` adapters |
| Audio output | `system_profiler SPAudioDataType` | `pactl` | unsupported |
| Partial downloads | directory scan | directory scan | directory scan |

## Hotkeys

Any `awake.*` method can be bound in `config.toml` (see [Tiling & Hotkeys](./tiling-and-hotkeys.md)):

```toml
[hotkeys]
"alt+shift+a" = { method = "awake.toggle" }
"alt+shift+e" = { method = "awake.end" }
"alt+shift+1" = { method = "awake.start", params = { mode = "duration", seconds = 3600 } }
```

## Verification status

Verified on macOS 26 / Apple silicon against a live daemon with an isolated `$HOME`: starting and ending a session creates and releases the `PreventUserIdleSystemSleep` and `PreventUserIdleDisplaySleep` IOKit assertions (seen in `pmset -g assertions`), an `app_running` trigger holds and releases them, an unsupported Wi-Fi probe surfaces as a trigger `error`, `until`, validation errors and persistence. Unit tests cover the engine, condition evaluation, store, settings validation, every probe parser and the service with fake backends.

**Not verified:** Windows and Linux at runtime (cross type-checked only); closed-display mode on macOS (needs a root daemon); the screen saver launch and idle measurement; drive alive on a real external drive; battery-threshold endings on a real discharging battery; USB, Bluetooth, VPN, audio and external-display probes with real devices; the UI page and tray menu in a live window.
