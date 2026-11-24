# Wallpaper

Static wallpapers, a media library, rotation and live (video / gif / image / shader scene)
wallpapers. Code: `crates/multibit-wallpaper` (logic), `crates/multibit-core/src/modules/wallpaper.rs`
(`Module` glue, `shutdown` stops rotation and live children), `live/` (Qt renderer `multibit-live`).

Display ids are zero-based indexes in the OS display order (macOS `NSScreen.screens`,
Windows `IDesktopWallpaper` monitor index, Linux output order of the tool, Qt `QGuiApplication::screens()`
for `multibit-live`).

## Protocol

| method | params | result |
|---|---|---|
| `wallpaper.set` | `{path, display?, mode?}` (`mode`: fill\|fit\|stretch\|center\|tile, default fill) | `{}`-style ok |
| `wallpaper.get` | – | `{displays:[{id, path\|null}]}` (OS value where it can be read, else the last path set through the daemon) |
| `wallpaper.library.list` | – | `[{path,name,kind:image\|video\|gif\|scene,size}]` |
| `wallpaper.library.add` | `{path}` (copied into `data_dir()/wallpapers/`) | the new item |
| `wallpaper.library.remove` | `{path}` (library path or bare name; traversal rejected) | ok |
| `wallpaper.online.sources` | – | `[{id,name,license}]` (`wallhaven`, `bing`) |
| `wallpaper.online.search` | `{source, query?, page?}` (`query`/`page` Wallhaven only; Bing returns the 8 latest) | `[{source,id,title,thumb,url,page_url,width,height,license}]` |
| `wallpaper.online.download` | `{url}` (a `url` from a search result) | the new library item |
| `wallpaper.live.start` | `{path, display?, muted?=true, mode?}`; `path` = video/gif/image file or `scene:aurora\|matrix\|waves` | ok |
| `wallpaper.live.stop` | `{display?}` | ok |
| `wallpaper.live.status` | – | `{running, items:[{display,path,pid}]}` |
| `wallpaper.live.scenes` | – | `[{id,name}]` |
| `wallpaper.rotate.start` | `{dir?\|paths?, interval_secs, shuffle?, live?}` | ok |
| `wallpaper.rotate.stop` | – | ok |
| `wallpaper.rotate.status` | – | `{running, interval_secs, current}` |

`wallpaper.set` accepts images only; gifs/videos are rejected with a pointer to `live.start`.
Errors are typed strings (invalid argument, unsupported, not found, backend); nothing succeeds
silently. `tile` is rejected with `Unsupported` on macOS (no OS tiling) and for video/scene live
sources.

## Online sources

`online.rs`. Wallhaven (SFW, general category, at least 1920x1080; no API key) and the Bing daily
image (`HPImageArchive`, `_UHD` rendition). Search is blocking HTTP via `ureq`, run on the daemon's
blocking pool. Downloads accept only `https://` URLs on `w.wallhaven.cc` / `www.bing.com`, never
follow redirects, require an `image/jpeg|png|webp` content type, cap the size at 100 MiB and derive
the library file name from the URL (sanitized). Licenses differ per image; each result carries the
source's license note and a `page_url`. The Qt UI shows them in the Wallpapers page, Online card.

## Static setters (argv only, no shell)

- **macOS**: `NSWorkspace setDesktopImageURL:forScreen:options:` via objc2 (no Automation prompt). Modes fill/fit/stretch/center.
- **Windows**: `IDesktopWallpaper` COM, per monitor, all five modes.
- **Linux** (chosen from `XDG_CURRENT_DESKTOP`/session env): Hyprland (`hyprctl hyprpaper`), sway
  (`swaymsg output … bg`), GNOME/Budgie/Unity/Pantheon, Cinnamon, MATE (`gsettings`), KDE
  (`plasma-apply-wallpaperimage`, fill only), Xfce (`xfconf-query`, per display), `feh` fallback. Table
  with per-desktop mode/display support is in `backend/linux.rs`. Tools that cannot do per-display
  return `Unsupported` when `display` is given.

## Live wallpapers: `multibit-live`

```
multibit-live <path-or-scene:id> [--display N] [--muted] [--mode fill|fit|stretch|center|tile] [--parent-pid PID]
```

One borderless Qt Quick window per target display (all displays when `--display` is omitted),
placed behind everything and click-through. Exit codes: 0 clean, 2 usage, 3 this session cannot
host a wallpaper (the supervisor never retries 2/3).

Content: video via Qt Multimedia `MediaPlayer` + `VideoOutput` (infinite loop; `--muted` mutes),
`AnimatedImage` for gifs, `Image` for images, and QML `ShaderEffect` scenes (`live/shaders/*.frag`,
compiled with `qt_add_shaders`): `aurora`, `matrix`, `waves`. Scenes tick at ~30 fps from a timer.
Video has no centered/tiled output mode: `center` and `tile` fall back to `fit`.

Placement per OS (`live/src/placement_*`):

- **macOS**: `.mm`, window level `kCGDesktopWindowLevelKey + 1` (above the system wallpaper, below desktop icons), `canJoinAllSpaces | stationary | ignoresCycle`, `ignoresMouseEvents`, accessory activation policy (no Dock icon).
- **Windows**: Progman `0x052C` message, window re-parented into the `WorkerW` host (Progman child on newer builds), `WS_EX_NOACTIVATE|TRANSPARENT`.
- **Linux X11**: `_NET_WM_WINDOW_TYPE_DESKTOP`, `_NET_WM_STATE_BELOW|STICKY|SKIP_TASKBAR|SKIP_PAGER`, all desktops (raw xcb).
- **Linux Wayland**: wlr-layer-shell (background layer, anchored on all edges) through optional LayerShellQt
  (found at configure time). Without it, or without compositor support, it prints a message on stderr
  and exits 3.

Process lifetime: SIGTERM/SIGINT quit cleanly (self-pipe + `QSocketNotifier`; Windows console
handler); `--parent-pid` makes the renderer exit within ~2 s of the daemon dying.

### Supervision (`live.rs`)

- Binary lookup: `MULTIBIT_LIVE_BIN`, next to the daemon executable, then `PATH`; a missing binary is a typed error naming the cmake command.
- One child per target (`display` or all). Starting waits ~0.8 s so an immediate failure (exit 2/3 with its reason) is returned to the caller.
- Crash restart with exponential backoff (1 s → 30 s cap), at most 5 restarts; a child that stays up 30 s resets the counter; exit codes 0/2/3 are never restarted.
- `stop` sends SIGTERM (kill on Windows), then kills after 2 s; daemon `shutdown` stops all.
- Pids are recorded in `data_dir()/wallpapers/live-pids.json`; the next daemon start terminates recorded pids that still run `multibit-live` (name re-checked so recycled pids are safe).

### Build

```
cd live && cmake -S . -B build -G Ninja -DCMAKE_PREFIX_PATH=/opt/homebrew && cmake --build build
```

Qt 6.5+ (`Quick`, `Multimedia`, `ShaderTools`; LGPL only). Linux additionally needs `xcb` dev files
and optionally `LayerShellQt`. Copy `live/build/multibit-live` next to `multibitd`.
`live/build` must be git-ignored.

## Rotation

A thread applies the next file every `interval_secs` (sequential or shuffled without repeats before
everything was seen); new files in `dir` are picked up; a failing item consumes the interval instead of
spinning. `live:true` includes videos/gifs and drives `multibit-live` instead of the static setter.

## Verification status

Verified on macOS (this Mac): cargo unit tests (fake backend / fake spawner / fake clock, Linux and
Windows command construction), `multibit-live` built with Qt 6.12 and run with `scene:aurora|matrix|waves`,
a generated mp4 and gif: CGWindowList shows one window at layer `-2147483622` (normal windows are layer 0)
with the full display bounds, process alive, ~5–13 % CPU of one core at 4 s, clean exit 0 on SIGTERM,
exit 2 on bad usage, exit when the parent pid dies.
Not verified (no Windows/Linux host): the Windows `IDesktopWallpaper` backend and WorkerW attach, all Linux
tools, X11 desktop-type window, Wayland layer shell, and the C++ for those platforms was not compiled
(Rust crate is checked with `cargo check --target x86_64-unknown-linux-gnu` / `x86_64-pc-windows-msvc`).
