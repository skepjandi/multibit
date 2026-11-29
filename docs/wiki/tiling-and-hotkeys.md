# Tiling, configuration and global hotkeys

Owner crates: `multibit-layout` (rectangles), `multibit-tiling` (pure state machine),
`multibit-config` (`config.toml`), `multibit-core` (`engine.rs`, `hotkeys.rs`, `service.rs`),
`multibit-platform` (`macos.rs`, `macos_hotkeys.rs`), plus the daemon and CLI wiring.

## Model (AeroSpace-like, multi-display)

* Workspaces are numbered globally `1..=N` (`tiling.workspaces`, default 10). Every display shows
  exactly one workspace. Switching to a workspace visible on another display focuses that display;
  switching to a hidden one shows it on the focused display.
* A new window joins the workspace shown on the display nearest to its center. Dragging a tiled
  window to another display moves it to that display's workspace.
* Floating windows (toggled by hand or matched by a `[[float_rules]]` entry) are in no workspace
  and are never moved or hidden. Manual toggles beat rules.
* Hidden windows are parked in a bottom corner of their home display: bottom-right, or bottom-left
  when a neighbor display sits to the right, so they never appear on another display.
* Display hot-unplug merges the removed display's visible workspace into the first remaining
  display; hot-plug gives the new display a free workspace. Windows are never lost.
* Disabling tiling (or daemon shutdown) restores every window's original frame.
* `engine.rs` reads displays/windows from the `WindowBackend`, feeds `Tiler`, and applies the
  result; it re-reads the desktop before and after each command.

## Protocol

| Method | Params | Result |
|---|---|---|
| `tiling.status` | - | `{enabled,last_error,active_workspace,focused_display,displays:[{id,primary,area,active_workspace}],workspaces:[{index,display,layout,main_ratio,windows,focused}],floating}` |
| `tiling.enable` | `{enabled}` | status |
| `tiling.toggle_enabled` | - | status |
| `tiling.focus` / `tiling.swap` | `{direction}` | null (focus crosses to the adjacent display at the edge) |
| `tiling.focus_display` / `tiling.move_to_display` | `{direction}` | null |
| `tiling.workspace` / `tiling.move_to_workspace` | `{index}` | null |
| `tiling.layout` | `{layout}` | null |
| `tiling.cycle_layout`, `tiling.toggle_float`, `tiling.balance` | - | null |
| `tiling.resize` | `{direction, amount?=0.05}` (right/down grow main pane, left/up shrink; `0<amount<=0.8`) | null |
| `config.get` | - | `{tiling,float_rules,hotkeys:{chord:{method,params}},path,error}` |
| `config.reload` | - | same as `config.get`; error (previous settings stay active) if the file is invalid |
| `hotkeys.list` | - | `[{chord,method,params,registered,error}]` |
| `hotkeys.status` | - | `{enabled,permission_ok,error}` |

All tiling commands fail with a typed error while tiling is disabled.

## `config.toml`

Location: `<config_dir>/config.toml` (macOS `~/Library/Application Support/multibit`, Windows
`%APPDATA%\multibit`, Linux `$XDG_CONFIG_HOME/multibit`). Missing file = defaults. Unknown keys
and out-of-range values are errors naming the key. An invalid file at daemon start leaves the
defaults active and is reported in `config.get.error`; the daemon still starts.

```toml
[tiling]
gap = 8            # 0..=500
outer_gap = 8
main_ratio = 0.5   # 0.1..=0.9
layout = "dwindle" # dwindle | tall | wide | fullscreen
workspaces = 10    # 1..=99

[[float_rules]]    # all set fields must match (app: case-insensitive equality, title_contains: substring)
app = "Calculator"

[hotkeys]          # merged over the defaults; `false` removes one
"alt+h" = { method = "tiling.focus", params = { direction = "left" } }
"alt+q" = false
```

Setting `[[float_rules]]` replaces the default rules (macOS: Calculator, System Settings,
System Preferences). Any daemon method can be bound.

Default hotkeys (alt based, i3/AeroSpace-like): `alt+h/j/k/l` focus, `alt+shift+h/j/k/l` swap,
`alt+1..0` workspace 1..10, `alt+shift+1..0` move to workspace, `alt+comma/period` focus display
left/right, `alt+shift+comma/period` move to display, `alt+slash` cycle layout, `alt+shift+space`
toggle float, `alt+minus/equal` resize, `alt+shift+b` balance, `alt+shift+e` toggle tiling. On macOS also `shift+super+c` (Shift+Cmd+C): clipboard history popup, see [Clipboard](./clipboard.md).

## Global hotkeys

`HotkeyBackend::register` is called with the parsed chords; `core/hotkeys.rs` tracks which are
registered and why others are not (`hotkeys.list`). The daemon never fails when hotkeys cannot be
registered: `hotkeys.status` reports `permission_ok:false`, and registration is retried every 5 s
from the daemon tick. `config.reload` re-registers.

**macOS** (`macos_hotkeys.rs`): a `CGEventTap` (session, head-insert, active) on its own thread
with its own run loop. Matched key-downs (and the matching key-up) are dropped so the focused app
never sees them; the callback only queues the id, a worker thread runs the action. If macOS
disables the tap (timeout / user input) it is re-enabled from the callback. Matching is by ANSI key
code with exact modifiers (caps lock/fn ignored). Needs Accessibility; without it `register`
returns `PermissionDenied`.

## Change notifications

`WindowBackend::watch` (default `Unsupported`) lets a backend push "something changed". macOS
(`AXObserver`, own thread + run loop) subscribes per app to window created / focus / main window /
activated / hidden / shown and per window to destroyed / minimized / deminiaturized, and re-scans
apps, windows and displays every second. `Service::start_events` debounces bursts (40 ms) and runs
one reconcile. With notifications the daemon safety poll is 2 s; without (other OSes until they
implement `watch`, or no Accessibility permission) it falls back to 500 ms.

## CLI

`multibit tiling focus-display|move-to-display <dir>`, `tiling resize <dir> [amount]`,
`tiling balance`, `tiling cycle-layout`, `config [reload]`, `hotkeys [list|status]`.

## Verification status

Verified on macOS (arm64): unit tests (multi-display fake desktop, float rules incl. reload,
hot-unplug/plug, parking, config errors, hotkey dispatch with a fake backend, key-code table);
live daemon: tiling enable/switch workspace/disable restored the real window frame exactly,
`hotkeys.status` active, a `ctrl+alt+shift+f19` chord posted with `CGEventPost` triggered the bound
method, clean SIGTERM shutdown.

Not verified: live multi-display behavior on real hardware (only one display available; logic is
covered by fakes), live `AXObserver` event latency, Windows/Linux runtime. `multibit-platform`
checks for `x86_64-pc-windows-msvc` and `x86_64-unknown-linux-gnu`; `multibit-core` for Linux
cannot be checked on this host (a dependency needs a Linux C cross-compiler).
