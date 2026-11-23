# OpenWindow

Open-source desktop toolkit for macOS, Windows and Linux: tiling window manager, port and process manager, performance and stat watcher, download manager, and static and live wallpaper manager.

A Rust daemon (`openwindowd`) owns all OS access; a CLI (`openwindow`) and a Qt 6 / QML app are clients.

## Status

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Tiling window manager (10 workspaces, layouts, float rules, multi-display, global hotkeys) | working, verified live | written, never run | written (X11, Hyprland, Sway), never run |
| Port and process manager, stats history, sensors, alerts | working, verified live | written, never run | written, never run |
| Download manager (HTTP segmented + torrents) | working | written, never run | written, never run |
| Static and live wallpapers | working (live verified) | written, never run | written, never run |
| Qt/QML app | working | never built | never built |

"Never run" means type-checked for that OS and unit-tested on macOS only. Details and limits: [docs/wiki/platform-support.md](docs/wiki/platform-support.md) and [docs/wiki/roadmap.md](docs/wiki/roadmap.md).

## Quick start

```bash
cargo build --workspace
./target/debug/openwindowd &
./target/debug/openwindow stats
./target/debug/openwindow tiling enable    # macOS; needs Accessibility; quit other tilers first
```

## Docs

[Wiki index](docs/wiki/index.md) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Agent rules](AGENTS.md) · [Security](SECURITY.md)

## License

MIT. Qt is used under LGPL (dynamically linked).
