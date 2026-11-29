# UI

> Qt 6 / QML client in `ui/`. Talks to `multibitd` only through the [daemon protocol](./daemon-protocol.md).

## Structure

| File | Role |
|------|------|
| `ui/CMakeLists.txt` | Qt 6.5+ Quick, QuickControls2, Network, Widgets; QML module URI `MultiBit`; static lib `multibit-client`; tests |
| `ui/src/main.cpp` | Creates `DaemonClient` (`daemon`), `Desktop` (`desktop`), `Tray` (`tray`) context properties; Fusion style; loads `MultiBit/Main` |
| `ui/src/DaemonClient.{h,cpp}` | Generic `QLocalSocket` client: `call(method, params, callback)` |
| `ui/src/Desktop.h` | `openFolder(path)` via `QDesktopServices` |
| `ui/src/Tray.h` | `QSystemTrayIcon` + menu (toggle tiling, Keep awake submenu, open, quit), PNG icon from the qrc or the awake settings; absent when the platform has no tray |
| `ui/qml/Main.qml` | Window, sidebar, Ctrl+1..9 / Ctrl+0 / Ctrl+Shift+1.. page shortcuts, connection state, error toast |
| `ui/qml/Api.qml` (singleton) | `Api.call(method, params, done)` for user actions; failures emit `failed` (toast) |
| `ui/qml/DaemonPoll.qml` | Polls one method on an interval while `active`; exposes `result`, `error`, `refresh()` |
| `ui/qml/Theme.qml` (singleton), `Card`, `ErrorNote`, `LineChart`, `DirectionPad`, `TrayIcon` | Shared components; `TrayIcon` wires `tray` signals to the daemon |
| `ui/qml/awake/` | Components of the Awake page (session card, settings card, trigger list, trigger dialog, condition rows, pickers) and `AwakeLogic.js` (formatting, condition catalog) |
| `ui/qml/Equalizer.qml`, `ui/qml/equalizer/` | Equalizer page (`eq.*`, [Equalizer](./equalizer.md)): status and meters, device setup, file selector, modular list editor and raw text editor kept in sync through `eq.parse` / `eq.render`, per-kind rows (filter, graphic EQ bands, VST, ...), inline diagnostics, instant-save mode, response chart with clipping warning and benchmark. `EqualizerLogic.js` holds the pure logic (tested by `tst_equalizer`). Shortcut Ctrl+Shift+4 |
| `ui/qml/Format.js` | Byte / percent / duration formatting (tested by `tst_format`) |

Pages: Dashboard (`stats.snapshot`, `stats.history`, `stats.sensors`, alerts), Processes (`processes.list|kill|set_priority`), Ports (`ports.list|find|kill|kill_port`), Windows & Tiling (`tiling.*`, `windows.list|focus`, direction pad for focus/swap/move/resize/display), Downloads (`downloads.*`), Clipboard (`clipboard.*`), Wallpapers (`wallpaper.*` incl. live, scenes, rotation), Cleaner (`clean.scan|run`, `disk.analyze`), Settings (`config.get|reload`, `hotkeys.list|status`), Menu Bar (`menubar.*`, page 8; see [menu-bar.md](menu-bar.md): overview and permissions, drag-and-drop layout editor, behavior, appearance with live preview, spacing, search and hotkey samples), Awake (`awake.*`, page 11; see [awake.md](awake.md): session card with quick durations, custom duration, until-time, while-app and while-download starts; settings card with every `awake.settings` key; trigger list with a condition-builder dialog fed by `awake.environment`). Polls `awake.status` every 1 s and `awake.triggers.list` every 2 s while visible; `awake.environment` loads once and refreshes only while the trigger dialog, a picker or drive keep-alive needs it.

### App lifecycle

`ui/src/Lifecycle.h` (`lifecycle` in QML): `quit()` and `restart()` (quit, then reopen the bundle). On `aboutToQuit` it stops the daemon that sits next to the app (identified by `ping.pid` / `ping.exe`), waits up to 4 s, then SIGKILLs; a hard exit fires 3 s after `aboutToQuit`. With a tray icon, closing the window hides it (`quitOnLastWindowClosed` off) and activating the app shows it again.

### Updates

`ui/qml/UpdateCard.qml` (top of Settings) polls `update.status` (500 ms while downloading, else 5 s) and drives `update.check`, `update.install`, `update.apply` and `update.set_auto_check`; `Restart to update` passes `lifecycle.pid()` and then `lifecycle.quit()`. `Main.qml` polls every 30 s and shows a banner while a newer version exists. Text and button rules are in `ui/qml/update/UpdateLogic.js` (tested by `ui/tests/tst_update.qml`). See [Updates](./update.md).

### Onboarding

`ui/qml/Onboarding.qml` is a full-window overlay in `Main.qml` shown the first time `setup.status` says setup was not completed, and on `Api.onboardingRequested(step)` (Settings > Setup, the permissions banner). Steps: welcome, permissions (`permissions.status` polled every 1.5 s, `permissions.request`, `permissions.open_settings`; skipped when the OS lists none), done (`setup.complete`). `Main.qml` shows a banner while required permissions are missing. See [Onboarding](./onboarding.md).

### Mouse page

`ui/qml/MousePage.qml` plus `ui/qml/mouse/`: master Enable switch (`mouse.enable`) and a status line (`mouse.status`; Accessibility hint when permission is missing), Scrolling (smoothness, speed, trackpad simulation, reverse, one modifier picker per scroll mode), Pointer (acceleration, debounced tracking speed), Buttons (remap list, `Press a mouse button` capture via `mouse.capture_button`, editor, `Restore defaults` via `mouse.reset` behind a confirmation) and App profiles (picker over `mouse.apps`, per-app disable, scroll overrides that inherit or set each field, extra remaps, global remaps switched off per app). Every edit is applied to the page at once and queued; the queue runs serially, each write reading the latest `mouse.get`, applying the change and sending the full object with `mouse.set`, so controls never race. The editor offers only valid trigger/action pairs (drag gestures only for click-and-drag, scroll modes only for hold) and takes system actions, gestures and button names from `mouse.catalog`. Shortcut syntax is validated by the daemon and a rejection shows as an error on the page.


- Endpoint matches `crates/multibit-core/src/ipc.rs` (`$XDG_RUNTIME_DIR` or `$TMPDIR` + `/multibit/multibit.sock`; pipe name `multibit` on Windows).
- Reconnects with back-off 1 s to 8 s. Requests are matched to callbacks by `id`, so out-of-order responses work.
- Every callback runs exactly once with `(result, error)`: daemon error, offline (`daemon is not running`), disconnect, or client teardown.
- Methods the daemon does not know yet come back as an error string and render through `ErrorNote`/toast; no page assumes success.
- Teardown: `~DaemonClient` detaches the socket and fails pending calls before members die. (The original crash in `tst_client` was `QLocalSocket`, declared before the pending hash, emitting `disconnected` from its own destructor after the hash was destroyed.)

## Tray

`QSystemTrayIcon` with `qml/icons/tray.png` (PNG, so no SVG image-format plugin is required). The menu has Enable/Disable tiling, a **Keep awake** submenu, Open and Quit. The submenu shows a status line (`Awake - 1:23:45 left`, `Awake indefinitely`, `Not keeping awake`), one entry per `quick_durations_secs`, `Indefinitely` and `End session`. `Tray` exposes `awakeActive`, `awakeText`, `quickDurations`, `iconPath` and the signals `startAwakeRequested(seconds)` (0 = indefinite) and `endAwakeRequested`; `TrayIcon.qml` polls `awake.status` and `awake.settings.get` every 2 s while connected, honors `show_remaining` and `clock_24h`, swaps the icon for `icon_active` / `icon_idle` when set (bundled icon otherwise) and changes the tooltip while awake. The QML `Qt.labs.platform` tray was dropped because it logged `QSystemTrayIcon::setVisible: No Icon set`.

## Build and test

```
cmake -S ui -B build-ui -G Ninja -DCMAKE_PREFIX_PATH=/opt/homebrew
cmake --build build-ui && ctest --test-dir build-ui --output-on-failure
```

`tst_client` (offline error, out-of-order responses, fail on disconnect) uses a local `QLocalServer`; `tst_format` is a QtQuickTest of `Format.js`.

Verified on macOS: both tests pass; `QT_QPA_PLATFORM=offscreen build-ui/multibit-ui` runs with no Qt/QML warnings when no daemon is running (all pages show the offline state). Not verified: Windows/Linux builds, live-daemon rendering unless noted in the change report.

## Licensing

Only LGPL Qt modules (Quick, QuickControls2, Network, Widgets) are used and Qt must stay dynamically linked. Do not add GPL-only modules (Charts, Graphs).


## Visual design ("instrument panel")

The brief lives in `ui/DESIGN.md`; the short version:

- **Look:** dark graphite surfaces, hairline borders, 2 px corners, one amber accent, status-only teal/orange/red. The UI is dark regardless of the OS theme.
- **Type:** IBM Plex Mono (labels, numbers, states, paths) and IBM Plex Sans (names, prose), both SIL OFL 1.1 and bundled in the binary (`ui/qml/style/fonts/`, license text alongside), so it renders identically on every OS.
- **Where it lives:**
  - `ui/qml/style/` is the QML module `OWStyle`: the `Theme` singleton (every color, font name, radius, duration) and a custom Qt Quick Controls style (`Button`, `TextField`, `ComboBox`, `CheckBox`, `Switch`, `SpinBox`, `ProgressBar` as a 40-tick meter, `ScrollBar`, `Dialog`, `Menu`, `ItemDelegate`, ...). `main.cpp` selects it with `QQuickStyle::setStyle("OWStyle")` and `Basic` as fallback.
  - Shared page components in `ui/qml/`: `Card`, `Readout`, `PageHeader`, `Badge`, `LineChart`, `DirectionPad`, `ErrorNote`.
- **Rules for new UI:** take colors from `Theme` only, use the components above, make anything clickable a real control, keep `qsTr`, add `import OWStyle` to files that use `Theme`.
- **Shortcuts:** Cmd/Ctrl+1..9 switch to pages 1-9, Cmd/Ctrl+0 to page 10 (Menu Bar), Cmd/Ctrl+Shift+1 to page 11 (Awake), Cmd/Ctrl+Shift+2 to page 12 (Mouse) (Qt's `Ctrl` is Cmd on macOS).

Verified: both Qt tests pass, zero QML warnings offscreen against a live daemon, and every page was inspected in a real window on macOS. Not verified: Windows and Linux rendering, and the populated states of the wallpaper tiles and live downloads.

## Brand assets

The mark is an indigo rounded tile holding a tiled window layout (a tall white pane, a mint pane, an amber and a white bar): a tiled desktop. Sources and rasters live in `assets/logo/`:

| File | Use |
|---|---|
| `multibit-mark.svg` | mark only (the tile carries its own background, so it works on light and dark) |
| `multibit-logo-dark.svg`, `multibit-logo-light.svg` | mark + MULTIBIT wordmark (IBM Plex Mono SemiBold, text outlined to paths, no font needed) |
| `multibit-icon.svg`, `png/`, `multibit.icns`, `multibit.ico` | application icon (macOS bundle, Windows exe via `packaging/windows/multibit.rc`, Linux `.desktop`); the tray icon (`ui/qml/icons/tray.png`, `tray@2x.png`) is the same artwork at 64 and 128 px |
| `social-preview.png` | 1280x640 GitHub social preview (upload under Settings > General) |

Colors: indigo `#2b2a6f`, mint `#7cf0c8`, amber `#ffb547`, white; wordmark ink `#0a0b0d` on light, `#ece9e2` on dark. Regenerate with the script described in `assets/logo/README.md`.
