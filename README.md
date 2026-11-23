<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/openwindow-logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/logo/openwindow-logo-light.svg">
    <img alt="OpenWindow" src="assets/logo/openwindow-logo-light.svg" height="96">
  </picture>
</p>

<p align="center">
  Open-source desktop toolkit for macOS, Windows and Linux: tiling window manager, port and process manager,
  performance and stat watcher, download manager, and static and live wallpaper manager.
</p>

<p align="center">
  <a href="https://github.com/skepjandi/openwindow/releases/latest">Download</a> ·
  <a href="docs/wiki/index.md">Docs</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="docs/wiki/platform-support.md">Platform support</a>
</p>

A Rust daemon (`openwindowd`) owns all OS access; a CLI (`openwindow`) and a Qt 6 / QML app are clients.

## Download

[v0.0.1](https://github.com/skepjandi/openwindow/releases/tag/v0.0.1) is the first release. It is early software: the macOS build is the one that has been run and tested end to end.

| Platform | File | Contains | Verified |
|---|---|---|---|
| macOS (Apple silicon, macOS 26+) | `OpenWindow-0.0.1-macos-arm64.dmg` | app, daemon, CLI, live-wallpaper renderer | run and tested on macOS |
| macOS (Apple silicon) | `openwindow-0.0.1-macos-arm64-cli.tar.gz` | daemon and CLI only | run and tested on macOS |
| Windows (x64) | `openwindow-0.0.1-windows-x86_64.zip` | daemon and CLI only (no GUI yet) | cross-compiled; see release notes |
| Linux (x64) | `openwindow-0.0.1-linux-x86_64.tar.gz` | app, daemon, CLI, live-wallpaper renderer, bundled Qt | run in a container only |

The builds are unsigned (macOS: ad hoc). Each release lists SHA-256 checksums. First launch on macOS: right-click the app, then Open, or `xattr -dr com.apple.quarantine /Applications/OpenWindow.app`. The app starts its own daemon when it opens.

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
