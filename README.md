<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/multibit-logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/logo/multibit-logo-light.svg">
    <img alt="MultiBit" src="assets/logo/multibit-logo-light.svg" height="96">
  </picture>
</p>

<p align="center">
  Open-source desktop toolkit for macOS, Windows and Linux: tiling window manager, port and process manager,
  performance and stat watcher, download manager, mouse customization (smooth scrolling, button remaps, gestures), system-wide equalizer (Equalizer APO configuration language), and static and live wallpaper manager.
</p>

<p align="center">
  <a href="https://github.com/skepjandi/multibit/releases/latest">Download</a> ·
  <a href="docs/wiki/index.md">Docs</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="docs/wiki/platform-support.md">Platform support</a>
</p>

A Rust daemon (`multibitd`) owns all OS access; a CLI (`multibit`) and a Qt 6 / QML app are clients.

## Download

[v0.0.4](https://github.com/skepjandi/multibit/releases/tag/v0.0.4) is the latest release. From 0.0.3 the app can update itself (Settings > Updates, or `multibit update`); older versions are upgraded by hand once. It is early software: only the macOS build has been run on its real OS. Windows and Linux ship the daemon and command line only (no GUI yet).

| Platform | File | Contains | What was verified |
|---|---|---|---|
| macOS (Apple silicon, macOS 26+) | `MultiBit-0.0.4-macos-arm64.dmg` | app, daemon, CLI, live-wallpaper renderer | Installed from the DMG and run on macOS |
| macOS (Apple silicon) | `multibit-0.0.4-macos-arm64-cli.tar.gz` | daemon and CLI | Run on macOS |
| Windows (x64) | none in 0.0.4; [v0.0.2](https://github.com/skepjandi/multibit/releases/tag/v0.0.2) has `multibit-0.0.2-windows-x86_64.zip` | daemon and CLI | Cross-compiled; run under Wine only, not on real Windows |
| Linux | none in 0.0.4 | build from source (needs `libasound2-dev`); [v0.0.1](https://github.com/skepjandi/multibit/releases/tag/v0.0.1) has a CLI tarball | X11 and Sway run in containers |

All builds are unsigned (the macOS app is signed ad hoc). SHA-256 checksums are in the release notes. First launch on macOS: right-click the app, then Open, or `xattr -dr com.apple.quarantine /Applications/MultiBit.app`. The app starts its own daemon when it opens. Details and limits: [docs/wiki/packaging.md](docs/wiki/packaging.md).

## Status

| Feature | macOS | Windows | Linux |
|---|---|---|---|
| Tiling window manager (10 workspaces, layouts, float rules, multi-display, global hotkeys) | working, verified live | run under Wine, not on real Windows | X11 and Sway run in containers; Hyprland never run |
| Port and process manager, stats history, sensors, alerts | working, verified live | written, never run | written, never run |
| Download manager (HTTP segmented + torrents) | working | written, never run | written, never run |
| Menu bar manager (hide/show items, hidden sections, bar for notch Macs, search, tint and shape, spacing) | working; move and hover triggers not verified | n/a | n/a |
| Mouse customization (smooth scrolling, button remaps, drag gestures, per-app profiles, pointer tuning) | implemented; see [docs/wiki/mouse.md](docs/wiki/mouse.md) for what was verified | not implemented (reports unsupported) | not implemented (reports unsupported) |
| System-wide equalizer (Equalizer APO language: parametric and graphic EQ, convolution, VST 2, loudness; relays a loopback device to your output) | DSP, service and CoreAudio relay run (muted); needs a loopback device; see [docs/wiki/equalizer.md](docs/wiki/equalizer.md) | written, never run | written, never run (needs `libasound2-dev`) |
| Static and live wallpapers | working (live verified) | written, never run | written, never run |
| Qt/QML app | working | never built | never built |

"Never run" means type-checked for that OS and unit-tested on macOS only. Details and limits: [docs/wiki/platform-support.md](docs/wiki/platform-support.md) and [docs/wiki/roadmap.md](docs/wiki/roadmap.md).

## Quick start

```bash
cargo build --workspace
./target/debug/multibitd &
./target/debug/multibit stats
./target/debug/multibit tiling enable    # macOS; needs Accessibility; quit other tilers first
```

## Docs

[Wiki index](docs/wiki/index.md) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Agent rules](AGENTS.md) · [Security](SECURITY.md)

## License

MIT. Qt is used under LGPL (dynamically linked).
