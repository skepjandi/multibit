# Daemon Protocol

> Wire format and methods served by `multibitd`. Source: `crates/multibit-core/src/protocol.rs`, `service.rs`, `ipc.rs`.

## Endpoint

| OS | Endpoint |
|----|----------|
| macOS / Linux | `$XDG_RUNTIME_DIR/multibit/multibit.sock`, else `$TMPDIR/multibit/multibit.sock`, else `/tmp/multibit/multibit.sock` |
| Windows | namespaced pipe `multibit` (`\\.\pipe\multibit`) |

The unix socket's directory is created with mode `0700` by `ipc::prepare`. The Windows pipe path is derived from the `interprocess` namespaced name and has not been tested on Windows yet.

## Framing

One JSON object per line (`\n`-terminated). The server answers each request with one response line; responses on a connection arrive in request order.

```json
{"id": 1, "method": "ports.kill", "params": {"pid": 4242}}
{"id": 1, "result": null}
{"id": 1, "error": "refusing to terminate pid 1"}
```

`result` and `error` are mutually exclusive and omitted when absent. A line that is not valid JSON yields `{"id": 0, "error": "invalid request: ..."}`.

## Methods

| Method | Params | Result |
|--------|--------|--------|
| `ping` | none | `{ "version": string, "pid": u32, "exe": string\|null }`; the app uses `pid` and `exe` to stop a daemon bundled with it when it quits |
| `stats.snapshot` | none | `Snapshot` — see [Ports & Stats](./ports-and-stats.md) |
| `ports.list` | none | `PortEntry[]` |
| `ports.kill` | `{ "pid": u32 }` | `null`; error if pid is 0/1, the daemon itself, missing, or cannot be killed |
| `windows.list` | none | `WindowInfo[]` (every layer-0 window, read-only); error `window management is not implemented for <os> yet` where unsupported |
| `windows.managed` | none | `WindowInfo[]` — standard, non-minimized, non-fullscreen windows. macOS: needs Accessibility |
| `windows.set_frame` | `{ id, x, y, width, height }` | `null`; unknown ids are skipped silently |
| `windows.focus` | `{ id }` | `null` |
| `tiling.status` | none | `{ enabled, last_error, active_workspace, workspaces: [{ index, layout, windows, focused }], floating }` |
| `tiling.enable` | `{ enabled: bool }` | status. Enabling fails fast if the backend or permission is missing; disabling restores every window's pre-tiling frame |
| `tiling.focus` / `tiling.swap` | `{ direction: left\|right\|up\|down }` | `null` |
| `tiling.workspace` | `{ index }` (1–10) | `null` |
| `tiling.move_to_workspace` | `{ index }` (1–10) | `null` |
| `tiling.layout` | `{ layout: dwindle\|bsp\|tall\|wide\|fullscreen }` | `null`; applies to the active workspace |
| `tiling.toggle_float` | none | `null` |

All `tiling.*` commands except `status` and `enable` fail with `tiling is disabled; enable it first` while disabled.

Module methods are documented on their own pages: `permissions.*` and `setup.*` ([Onboarding](./onboarding.md)), `downloads.*` ([Downloads](./downloads.md)), `wallpaper.*` ([Wallpaper](./wallpaper.md)), `clipboard.*` ([Clipboard](./clipboard.md)), `keyboard.*` ([Keyboard](./keyboard.md)), `awake.*` ([Awake](./awake.md)), `mouse.*` ([Mouse](./mouse.md)), `eq.*` ([Equalizer](./equalizer.md)), `update.*` ([Updates](./update.md)).

Unknown methods return `unknown method: <name>`.

## Compatibility rules

- Adding methods or result fields is non-breaking.
- Renaming/removing methods or changing param/result shape requires a version bump and updating this page, the CLI and `ui/src/DaemonClient.cpp`.
