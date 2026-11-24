# UI

> Qt 6 / QML client in `ui/`. Talks to `openwindowd` only through the [daemon protocol](./daemon-protocol.md).

## Structure

| File | Role |
|------|------|
| `ui/CMakeLists.txt` | Qt 6.5+ Quick, QuickControls2, Network, Widgets; QML module URI `OpenWindow`; static lib `openwindow-client`; tests |
| `ui/src/main.cpp` | Creates `DaemonClient` (`daemon`), `Desktop` (`desktop`), `Tray` (`tray`) context properties; Fusion style; loads `OpenWindow/Main` |
| `ui/src/DaemonClient.{h,cpp}` | Generic `QLocalSocket` client: `call(method, params, callback)` |
| `ui/src/Desktop.h` | `openFolder(path)` via `QDesktopServices` |
| `ui/src/Tray.h` | `QSystemTrayIcon` + menu (toggle tiling, open, quit), PNG icon from the qrc; absent when the platform has no tray |
| `ui/qml/Main.qml` | Window, sidebar, Ctrl+1..8 shortcuts, connection state, error toast |
| `ui/qml/Api.qml` (singleton) | `Api.call(method, params, done)` for user actions; failures emit `failed` (toast) |
| `ui/qml/DaemonPoll.qml` | Polls one method on an interval while `active`; exposes `result`, `error`, `refresh()` |
| `ui/qml/Theme.qml` (singleton), `Card`, `ErrorNote`, `LineChart`, `DirectionPad`, `TrayIcon` | Shared components; `TrayIcon` wires `tray` signals to the daemon |
| `ui/qml/Format.js` | Byte / percent / duration formatting (tested by `tst_format`) |

Pages: Dashboard (`stats.snapshot`, `stats.history`, `stats.sensors`, alerts), Processes (`processes.list|kill|set_priority`), Ports (`ports.list|find|kill|kill_port`), Windows & Tiling (`tiling.*`, `windows.list|focus`, direction pad for focus/swap/move/resize/display), Downloads (`downloads.*`), Clipboard (`clipboard.*`), Wallpapers (`wallpaper.*` incl. live, scenes, rotation), Cleaner (`clean.scan|run`, `disk.analyze`), Settings (`config.get|reload`, `hotkeys.list|status`), Menu Bar (`menubar.*`, page 8; see [menu-bar.md](menu-bar.md): overview and permissions, drag-and-drop layout editor, behavior, appearance with live preview, spacing, search and hotkey samples).

## DaemonClient

- Endpoint matches `crates/openwindow-core/src/ipc.rs` (`$XDG_RUNTIME_DIR` or `$TMPDIR` + `/openwindow/openwindow.sock`; pipe name `openwindow` on Windows).
- Reconnects with back-off 1 s to 8 s. Requests are matched to callbacks by `id`, so out-of-order responses work.
- Every callback runs exactly once with `(result, error)`: daemon error, offline (`daemon is not running`), disconnect, or client teardown.
- Methods the daemon does not know yet come back as an error string and render through `ErrorNote`/toast; no page assumes success.
- Teardown: `~DaemonClient` detaches the socket and fails pending calls before members die. (The original crash in `tst_client` was `QLocalSocket`, declared before the pending hash, emitting `disconnected` from its own destructor after the hash was destroyed.)

## Tray

`QSystemTrayIcon` with `qml/icons/tray.png` (PNG, so no SVG image-format plugin is required). The QML `Qt.labs.platform` tray was dropped because it logged `QSystemTrayIcon::setVisible: No Icon set`.

## Build and test

```
cmake -S ui -B build-ui -G Ninja -DCMAKE_PREFIX_PATH=/opt/homebrew
cmake --build build-ui && ctest --test-dir build-ui --output-on-failure
```

`tst_client` (offline error, out-of-order responses, fail on disconnect) uses a local `QLocalServer`; `tst_format` is a QtQuickTest of `Format.js`.

Verified on macOS: both tests pass; `QT_QPA_PLATFORM=offscreen build-ui/openwindow-ui` runs with no Qt/QML warnings when no daemon is running (all pages show the offline state). Not verified: Windows/Linux builds, live-daemon rendering unless noted in the change report.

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
- **Shortcuts:** Cmd/Ctrl+1..8 switch pages (Qt's `Ctrl` is Cmd on macOS).

Verified: both Qt tests pass, zero QML warnings offscreen against a live daemon, and every page was inspected in a real window on macOS. Not verified: Windows and Linux rendering, and the populated states of the wallpaper tiles and live downloads.

## Brand assets

The mark is a 2x2 grid of tiles with the bottom-right tile lit amber: a tiled desktop with one focused window. Sources and rasters live in `assets/logo/`:

| File | Use |
|---|---|
| `openwindow-mark.svg`, `openwindow-mark-light.svg` | mark only, for dark / light backgrounds |
| `openwindow-logo-dark.svg`, `openwindow-logo-light.svg` | mark + OPENWINDOW wordmark (IBM Plex Mono SemiBold, text outlined to paths, no font needed) |
| `openwindow-icon.svg`, `png/`, `openwindow.icns`, `openwindow.ico` | application icon (macOS bundle, Windows exe via `packaging/windows/openwindow.rc`, Linux `.desktop`) |
| `openwindow-glyph.svg` | small glyph for the tray (`ui/qml/icons/tray.png`, `tray@2x.png`) |
| `social-preview.png` | 1280x640 GitHub social preview (upload under Settings > General) |

Colors: tiles `#4a4f59` on dark (`#c4c7ce` on light), accent `#ffb224`, background `#0a0b0d`. Regenerate with the script described in `assets/logo/README.md`.
