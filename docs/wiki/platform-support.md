# Platform Support

> What works where. Keep this table accurate when behavior changes. "Verified" = run on that OS by a person or this repo's tests; "Compiles" = type-checked for that target and unit-tested on macOS, **never run on that OS**.

| Feature | macOS | Windows | Linux |
|---------|-------|---------|-------|
| Daemon, CLI | Verified | Compiles | Compiles |
| QML UI | Verified (tests + offscreen run against a live daemon) | Not built | Not built |
| Stats, history, sensors, alerts | Verified | Compiles (`sysinfo`, WinAPI battery) | Compiles (`sysinfo`, sysfs, NVML) |
| Processes (list, kill, priority) | Verified | Compiles | Compiles |
| Ports (list, find, kill) | Verified | Compiles (`listeners`) | Compiles |
| Window list / move / resize / focus | Verified live | Compiles ([Windows backend](./windows-backend.md)) | X11 and Sway run in containers (windows, tiling, restore); Hyprland compiles and is fake-socket tested only ([Linux backend](./linux-backend.md)); GNOME/KDE Wayland unsupported by design |
| Tiling, 10 workspaces, float rules, multi-display | Verified live on one display; multi-display via fake-desktop tests only | Compiles | Compiles |
| Global hotkeys | Verified live (real keystrokes) | Compiles (`RegisterHotKey`) | X11 compiles (`XGrabKey`); Hyprland/Sway: configure binds in the compositor |
| Event-driven retiling | Verified live (AXObserver) | Polling | Polling |
| Downloads (HTTP, segmented, resume) | Verified (integration tests + live) | Not compile-checked here (`ring` needs MSVC headers); only `write_at` is OS-specific | Not compile-checked here (needs a Linux C toolchain); CI builds it |
| Torrents | Verified with loopback tests; no real swarm tested | not checked, as above | not checked, as above |
| Menu bar manager (hide/show items, bar, search, appearance, spacing) | Implemented; see [Menu Bar](./menu-bar.md) for what was and was not verified | Not applicable | Not applicable |
| Cleaner (`clean.*`, `disk.analyze`; [Cleaner](./cleaner.md)) | Verified (tests + live daemon, throwaway home) | Compiles; paths never checked on Windows | Layout unit-tested; paths never checked on Linux |
| Keyboard remapping (Karabiner-style, [Keyboard](./keyboard.md)) | Implemented, not verified live (`CGEventTap`; needs Accessibility + Input Monitoring) | `Unsupported` | `Unsupported` |
| Clipboard history (text, [Clipboard](./clipboard.md)) | Verified live (`NSPasteboard` via `arboard`) | Compiles (`arboard`, Win32 clipboard) | Compiles (`arboard`: X11, Wayland data-control) |
| Keep awake: sessions, triggers, drive alive ([Awake](./awake.md)) | Verified live (IOKit assertions seen in `pmset -g assertions`, triggers, probes); closed-display mode needs a root daemon, not run; screen saver launch not run | Compiles (`SetThreadExecutionState`); probes `netsh`/`rasdial` never run; USB, Bluetooth, audio probes unsupported | Compiles (`systemd-inhibit`, sysfs, `nmcli`, `pactl`, `bluetoothctl`); never run |
| Mouse customization (smooth scroll, button remaps, gestures, per-app, pointer; [Mouse](./mouse.md)) | Implemented; see [Mouse](./mouse.md) for what was verified | Not implemented (reports unsupported) | Not implemented (reports unsupported) |
| System-wide equalizer (Equalizer APO language, relay between devices; [Equalizer](./equalizer.md)) | DSP, compiler, service and the CoreAudio relay run (muted, with the real microphone and speakers); no loopback device or listening test | Compiles (WASAPI via `cpal`, registry functions); never run | Needs `libasound2-dev` to build; never run |
| Static wallpaper | Not run live (command layer tested) | Compiles (`IDesktopWallpaper`) | Compiles (GNOME, KDE, Xfce, Cinnamon, MATE, sway, Hyprland, feh) |
| Live wallpaper (`multibit-live`) | Verified live (desktop layer, restart on crash) | Not built (WorkerW code written) | Not built (X11 / layer-shell code written) |

## Permissions

The app walks new users through the macOS permissions and the daemon reports them through `permissions.status`; see [Onboarding](./onboarding.md).

- **macOS:** `windows.managed`, moving, focusing, tiling and global hotkeys need Accessibility for the process that launched `multibitd` (e.g. your terminal). Window titles in `windows.list` need Screen Recording. If permission is missing the daemon keeps running; `hotkeys.status` reports it and registration is retried every 5 s.
- **macOS, mouse module:** needs Accessibility (event tap and posting events) for the process that launched `multibitd`; `mouse.status.permission` reports it.
- **Windows:** controlling elevated windows requires an elevated daemon.
- **Linux Wayland:** managing other clients' windows is compositor-specific; only Hyprland and Sway are supported. Global shortcuts are not available outside X11.

## Conflicts

Running another tiler (AeroSpace, Amethyst, HyprMac, yabai) at the same time makes both fight over frames. Quit the other one first.

## Store and sandbox constraints (unverified)

- **Mac App Store** requires the sandbox, forbids private APIs (the window manager uses `_AXUIElementGetWindow`), and Qt's LGPLv3 relink requirement conflicts with Apple's signed distribution. Realistic store edition: stats, downloads, wallpapers only. Primary distribution is a notarised DMG / Homebrew.
- **Microsoft Store** (MSIX, full trust) and **Flathub** (needs broad permissions for X11 window control and process access) are expected to be viable.
