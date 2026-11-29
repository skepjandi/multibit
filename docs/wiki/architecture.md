# Architecture

> MultiBit tech stack, crate layout, data flow and the decisions behind them.

## What is MultiBit?

An open-source desktop toolkit for macOS, Windows and Linux: a tiling window manager, port manager, performance/stat watcher, disk cleaner, and (planned) download manager and static/live wallpaper manager. One Rust daemon owns all OS access; thin clients talk to it.

## Tech stack

| Layer | Technology |
|-------|-----------|
| Daemon, CLI, modules | Rust (edition 2021, tokio) |
| IPC | `interprocess` local sockets, newline-delimited JSON (`serde_json`) |
| System stats | `sysinfo` 0.37 |
| Listening sockets | `listeners` |
| macOS windows | `core-graphics` / `core-foundation` (`CGWindowListCopyWindowInfo`), `accessibility-sys` (move/resize/focus) |
| UI | Qt 6 Quick / QML, C++17 client class, CMake |
| License | MIT; Qt used under LGPL, dynamically linked |

## Crate layout

```
crates/
  multibit-core/      protocol types, Service (request dispatch), TilingEngine, ipc endpoint
  multibit-stats/     Collector -> Snapshot (CPU, memory, disks, networks, top processes)
  multibit-ports/     list listening sockets, terminate a pid
  multibit-layout/    pure tiling geometry (Rect, Layout, compute)
  multibit-tiling/    Tiler: workspaces, focus, float (pure state machine)
  multibit-platform/  WindowBackend trait + per-OS implementations
  multibit-daemon/    `multibitd` binary: socket server around Service
  multibit-cli/       `multibit` binary: one request per invocation
  multibit-downloads/ HTTP segmented downloader + librqbit torrents
  multibit-cleaner/   junk scan/clean rule tables, project-artifact purge, disk analysis
  multibit-clipboard/ clipboard history: watcher thread, history list, JSON store
  multibit-keyboard/  key remapping: Karabiner-compatible rule compiler, engine, keyboard.json
  multibit-mouse/     mouse customization: settings model, pure scroll and button engines, CGEventTap backend (macOS), JSON store
  multibit-wallpaper/ static wallpaper setters, library, rotation, live-process supervision
  multibit-awake/     keep-awake sessions and triggers: engine, condition probes, per-OS power assertions
  multibit-eq/        system-wide equalizer: expression language, Equalizer APO config compiler, filters, FFT convolution, VST 2 host, device relay (cpal)
  multibit-update/    release check against GitHub, verified download, macOS app self-install (staged swap)
ui/                     Qt/QML client (DaemonClient.cpp + qml/)
menubar/                `multibit-menubar`: macOS AppKit helper that owns menu bar status items, overlays and panels (Objective-C++, no Qt); the daemon proxies `menubar.*` to it
live/                   `multibit-live`: Qt renderer for live wallpapers (separate process)
```

## Data flow

```mermaid
flowchart LR
  CLI[multibit CLI] -->|JSON line| Sock[(local socket)]
  UI[QML UI via DaemonClient] -->|JSON line| Sock
  Sock --> Daemon[multibitd]
  Daemon --> Service
  Service --> Stats[multibit-stats]
  Service --> Ports[multibit-ports]
  Service --> Engine[TilingEngine]
  Engine --> Tiler[multibit-tiling]
  Tiler --> Layout[multibit-layout]
  Engine --> Platform[WindowBackend per OS]
  Service --> Platform
```

The daemon also ticks every 500 ms (`Service::tick`) so tiling notices new, closed and focused windows, and calls `Service::shutdown` on SIGTERM/Ctrl-C to restore parked windows.

Each connection is handled on its own tokio task; every request runs in `spawn_blocking` because `sysinfo`, `listeners` and CoreGraphics calls are blocking. `Service` holds the single `Collector` behind a `Mutex` so CPU and network deltas are computed against the previous sample across all clients.

## Design decisions

- **Daemon + clients, not a monolith.** Window management needs a long-lived process with OS permissions; the UI can restart or crash independently. The UI never calls OS APIs.
- **QML as a separate process** (not `cxx-qt`) keeps the Rust core free of C++ bindings and keeps Qt's LGPL obligations limited to the UI binary.
- **Per-user private socket directory**, mode 0700, because the daemon can terminate processes. `fchmod` on sockets is not portable (it fails on macOS), so the directory carries the permission.
- **Honest unsupported backends.** An OS backend that does not exist returns `PlatformError::Unsupported`, which surfaces in the UI as a message rather than an empty list.
