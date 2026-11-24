# Window Manager

> Layout engine, tiling state, and the OS backends. Sources: `crates/openwindow-layout`, `openwindow-tiling`, `openwindow-core/src/engine.rs`, `openwindow-platform`.

## Layers

```mermaid
flowchart TB
  CLI[CLI / UI / future hotkeys] -->|tiling.* methods| Service
  Service --> Engine[TilingEngine - core/engine.rs]
  Engine --> Tiler[Tiler - workspaces, focus, float]
  Tiler --> Layout[layout::compute - pure geometry]
  Engine -->|WindowBackend trait| Backend[macOS AX / Windows / Linux]
```

- **`openwindow-layout`** — pure geometry: `compute(layout, area, count, params) -> Vec<Rect>`. Layouts: `dwindle` (BSP that splits the longer side, like Hyprland), `tall` (main pane left), `wide` (main pane top), `fullscreen`. Params: `gap`, `outer_gap` (default 8), `main_ratio` (default 0.5, clamped to 0.1–0.9). Tested for no overlap, no overflow, zero/one window, oversized gaps.
- **`openwindow-tiling`** — `Tiler`: 10 workspaces (each with its own layout), the active workspace, per-workspace focus, floating set. `sync(present_ids)` drops vanished windows and adds new ones to the *active* workspace. Directional focus/swap use window-center geometry from the computed placements. No OS access, fully unit-tested.
- **`TilingEngine`** — reads the desktop through `WindowBackend`, feeds `Tiler`, and applies the result:
  - Moves a window only if it is more than 2 points from its target.
  - **Workspace switch = parking.** (macOS refuses to put a window's top edge lower than ~32 pt above the screen bottom, so windows are parked at `bottom - 34` and anything at least 48 pt down and past the display's side counts as parked. Detecting them strictly at the corner made hidden windows look visible, and focus-following then dragged the workspace back: Option+1 "snapped to 2".) Windows of inactive workspaces are moved to the bottom-right corner of the display (`right-1, bottom-1`), keeping their size, as AeroSpace does; no native Spaces, no SIP changes. Switching back re-tiles them.
  - Remembers each window's first-seen frame; `tiling.enable false` and daemon shutdown (SIGTERM/Ctrl-C) restore those frames. A window found already parked (daemon crashed earlier) is re-tiled on enable, or centered on disable.
  - Commands re-read the desktop, mutate state, apply, then raise the target window. The 500 ms periodic tick follows OS focus, but ignores a focused window that is parked, so an empty workspace does not bounce you back.
  - Only windows whose center is on the primary display (or that are parked) are managed. Other displays are untouched.

## macOS backend

`crates/openwindow-platform/src/macos.rs`:

| Operation | API |
|-----------|-----|
| `list_windows` | `CGWindowListCopyWindowInfo` (no permission needed; titles need Screen Recording) |
| `managed_windows` | per-pid `AXUIElement` → `AXWindows`; keeps `AXSubrole == AXStandardWindow`, drops minimized and fullscreen |
| `set_frames` | `AXSize`, `AXPosition`, `AXSize` (size first so the new size is not clamped by the old position; again because moving can clamp it) |
| `focus_window` | app `AXFrontmost`, window `AXRaise` + `AXMain` |
| `focused_window` | system-wide `AXFocusedApplication` → `AXFocusedWindow` |
| `display_area` | `CGDisplay::main().bounds()` minus the menu bar height (found from the layer-24 window; 24 pt fallback). The Dock is not subtracted. |

All Accessibility calls require the process running `openwindowd` to be trusted (System Settings → Privacy & Security → Accessibility); otherwise `PlatformError::PermissionDenied("Accessibility")`. Messaging timeout per app is 0.5 s so one hung app cannot stall a tick.

**Private API:** `_AXUIElementGetWindow` maps an `AXUIElement` to its `CGWindowID`. It is the only private symbol used (AeroSpace does the same). It makes a Mac App Store build of the window manager unlikely; see [Platform Support](./platform-support.md).

**Conflicts:** running another tiler (AeroSpace, Amethyst, HyprMac) at the same time makes both fight over frames. Disable the other one first.

## Other OSes

Windows and Linux backends return `PlatformError::Unsupported`. Planned strategy: Windows via `windows-rs` + `SetWinEventHook`/`SetWindowPos`; Linux X11 via `x11rb`/EWMH; Wayland via Hyprland/Sway IPC (GNOME needs a shell extension). See [Roadmap](./roadmap.md).

## Not implemented yet

Global hotkeys (use the CLI from `skhd`/your own tool for now), window borders, resizing splits interactively, multi-monitor, per-app float rules, event-driven retiling (it polls every 500 ms), animation, a nested tree layout like i3/AeroSpace (layouts are flat lists).

## Reference projects and licenses

| Project | License | How it informed this design |
|---------|---------|-----------------------------|
| AeroSpace (Swift) | MIT | Off-screen workspace emulation, one private AX API, CLI-first, thread-per-app AX performance concern |
| Amethyst (Swift) | MIT | Flat layout set (tall, wide, column, fullscreen, BSP) |
| HyprMac (Swift) | MIT | Dwindle BSP, 10 workspaces, keyboard-first |
| komorebi (Rust) | Komorebi 2.0.0 (PolyForm Strict fork: no redistribution, no commercial use) | Daemon + CLI architecture only. **Do not copy code**; this project is MIT. |
