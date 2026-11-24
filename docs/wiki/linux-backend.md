# Linux backend

Source: `crates/multibit-platform/src/linux/`. It implements `WindowBackend` and
`HotkeyBackend` for Linux. Nothing is shared with the macOS/Windows code except the traits.

## Backend selection

`LinuxBackend::detect()` reads the environment once (`detect.rs`, pure and unit-tested):

| Order | Condition | Backend |
|---|---|---|
| 1 | `HYPRLAND_INSTANCE_SIGNATURE` set | Hyprland IPC (`$XDG_RUNTIME_DIR/hypr/<sig>/.socket.sock`, fallback `/tmp/hypr/<sig>/.socket.sock`) |
| 2 | `SWAYSOCK` set | Sway, i3-ipc protocol |
| 3 | `DISPLAY` set | X11 / EWMH (`x11rb`); also XWayland-only sessions |
| 4 | none | every call returns `PlatformError::Unavailable(details)` |

GNOME and KDE Wayland have no standard protocol to manage other clients' windows. With
`WAYLAND_DISPLAY` set and no `DISPLAY` the error says so, naming the desktop
(`XDG_CURRENT_DESKTOP`). With `DISPLAY` present on such a session, X11 mode only sees and moves
XWayland clients.

## Window backends

* **X11** (`x11.rs`, `ewmh.rs`): lists `_NET_CLIENT_LIST_STACKING` windows of type
  normal/dialog; `on_screen` = not `_NET_WM_STATE_HIDDEN` and on the current desktop (or
  sticky); managed = on screen and not fullscreen. Frames are set with a
  `_NET_MOVERESIZE_WINDOW` client message (NorthWest gravity: x/y are the frame's top-left, w/h the client size; flags for x/y/w/h, source = pager; direct ConfigureWindow when the WM does not advertise it) after
  removing maximized state; client geometry is converted to/from outer geometry through
  `_NET_FRAME_EXTENTS`. Focus uses `_NET_ACTIVE_WINDOW`. Displays come from RandR (active
  CRTCs, primary from RandR) and the usable area is the monitor minus
  `_NET_WM_STRUT(_PARTIAL)` of docks/panels (`_NET_WORKAREA` as fallback). The connection is
  lazy and reopened after it is lost.
* **Hyprland** (`hyprland.rs`): `j/monitors`, `j/clients`, `j/activewindow` and
  `dispatch ...` over a fresh socket connection per request. Window id = client address.
  Hyprland already tiles, so a window the engine places is first switched with
  `setfloating`, then `resizewindowpixel` / `movewindowpixel` are applied. When tiling is disabled and on backend drop
  (daemon shutdown) the windows it floated get `settiled` again (`WindowBackend::release`). Monitor scale, reserved
  areas (bars) and rotation are folded into logical-pixel areas; special-workspace windows
  count as visible only while that workspace is shown.
* **Sway** (`sway.rs`, `i3ipc.rs`): `GET_TREE` and `RUN_COMMAND`. Window id = container id.
  Tiled windows get `floating enable` before being sized; decoration (border/title) chrome
  is subtracted so the frame matches the requested rectangle. When tiling is disabled and on drop,
  `floating disable` is sent for the windows it floated. Outputs give the displays, with the
  workspace/bar-reserved rectangle.

Failures are typed (`Backend(..)` with the failing step, `Unavailable(..)` when no server).
No window id is ever invented; unknown ids in `set_frames` are skipped.

## Hotkeys

`LinuxHotkeys::register`:

* **X11**: `XGrabKey` on the root window for every binding, each also grabbed with
  CapsLock/NumLock variants (`keys.rs`). Keycodes are resolved from the server keyboard
  mapping. A dedicated thread reads events and calls the callback with the binding id.
  Grab conflicts (`BadAccess`) return a `Backend` error naming the chord. Dropping the guard
  ungrabs synchronously and wakes/joins the thread.
* **Hyprland / Sway**: Wayland has no client-side global key grab, so `register` returns
  `PlatformError::Unavailable` containing ready-to-paste config lines, e.g.

  ```
  # ~/.config/hypr/hyprland.conf
  bind = SUPER, H, exec, multibit tiling focus left
  bind = SUPER, 1, exec, multibit tiling workspace 1
  bind = SUPER SHIFT, 1, exec, multibit tiling move-to-workspace 1
  bind = SUPER SHIFT, F, exec, multibit call tiling.layout '{"layout":"tall"}'

  # ~/.config/sway/config
  bindsym Mod4+h exec multibit tiling focus left
  bindsym Mod4+1 exec multibit tiling workspace 1
  bindsym Mod4+Shift+f exec multibit call tiling.layout '{"layout":"tall"}'
  ```

  Any daemon method can be bound with `multibit call <method> '<json>'`.
* No display server at all: `Unavailable` with the detection details.

## Verification status

Verified on macOS (the cfg(test) build compiles the pure logic and the IPC clients):

* `cargo test -p multibit-platform`: 47 unit tests + 15 Windows-logic tests pass. They cover
  backend selection, EWMH state/strut/work-area/frame-extent math, keysym/modifier tables,
  Hyprland and Sway JSON parsing against realistic fixtures, the i3-ipc framing, and full
  request/response exchanges against fake Hyprland and Sway sockets.
* `cargo clippy -p multibit-platform --all-targets -- -D warnings` clean on macOS, and for
  `--target x86_64-unknown-linux-gnu` (this compiles the X11/x11rb code); `cargo check
  --target x86_64-pc-windows-msvc` passes.

Verified in Linux containers (aarch64 Fedora 43 / Debian sid under podman):

* `cargo test --workspace` passes on Linux.
* **X11** (Xvfb + openbox): window list, tiling, all layouts, resize/balance, workspaces
  (an empty workspace stays selected), float, `xdotool` key presses trigger the `XGrabKey`
  hotkeys, disable and SIGTERM/SIGINT restore every frame exactly. Also run (tiling, exact
  restore) with icewm, fluxbox, metacity and jwm; xfwm4 did not start in the container.
* **Sway 1.x** (headless wlroots, foot windows): window list, tiling, layouts, empty workspace,
  disable re-tiles the windows in Sway's own layout.

Found and fixed this way: StaticGravity left openbox one pixel off per request (restore drifted
by 1 px per enable/disable cycle), the last request was lost when the daemon exited right after
restoring (now a round trip follows each batch), an empty workspace flipped straight back because
window managers pull a parked window partly onto the screen, and Sway/Hyprland windows stayed
floating after `tiling disable`.

**Not verified:** a real Hyprland (0.57.2 aborts in `CBackend::create()` inside the container, with
or without a nested Wayland session and software GL; only the fake-socket tests cover it),
XWayland, real GPUs, and window managers that keep windows fully on screen (icewm and metacity
refuse to park a window off-screen, so hiding a workspace does not work there; the empty-workspace
flip-back follows). Fixture JSON mirrors documented formats but real compositors may differ
across versions (notably Hyprland `fullscreen` as bool or int and the pre/post 0.40 socket
directory, both handled).

Limitations: re-tiling on shutdown cannot run if the daemon is killed with SIGKILL; GNOME and
KDE Wayland are unsupported by design (reported as `Unavailable`).
