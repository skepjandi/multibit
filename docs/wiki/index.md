<p align="center"><img alt="MultiBit" src="https://raw.githubusercontent.com/skepjandi/multibit/main/assets/logo/multibit-logo-light.svg" height="72"></p>

# MultiBit Wiki

> Project knowledge base for contributors and AI agents. All pages are automatically synced to the [GitHub Wiki](https://github.com/skepjandi/multibit/wiki) on every merge to `main`.

## Pages

| Page | Description |
|------|-------------|
| [Setup](./setup.md) | Prerequisites, build, run the daemon, CLI and UI |
| [Architecture](./architecture.md) | Tech stack, crate layout, data flow, design decisions |
| [Daemon Protocol](./daemon-protocol.md) | Socket location, wire format, every method with params and results |
| [Menu Bar](./menu-bar.md) | macOS menu bar manager: sections, items, bar, search, appearance, spacing |
| [Window Manager](./window-manager.md) | Layout engine, tiling state, engine and backend trait |
| [Tiling & Hotkeys](./tiling-and-hotkeys.md) | Multi-display, `config.toml`, global hotkeys, events, tiling methods |
| [Windows Backend](./windows-backend.md) | Win32 window management and hotkeys |
| [Linux Backend](./linux-backend.md) | X11, Hyprland and Sway backends |
| [System Monitor](./system-monitor.md) | Processes, ports, stats history, sensors, alerts |
| [Downloads](./downloads.md) | HTTP segmented downloader and torrents |
| [Keyboard](./keyboard.md) | Karabiner-Elements-style key remapping: rules, profiles, event viewer, safety |
| [Clipboard](./clipboard.md) | Clipboard history: watcher, search, pin, copy-back, persistence, privacy |
| [Onboarding](./onboarding.md) | First-run setup and the OS permissions MultiBit asks for: `permissions.*`, `setup.*` |
| [Updates](./update.md) | Release check and self-install: `update.*`, `multibit update`, integrity and swap design |
| [Mouse](./mouse.md) | Mouse customization: smooth scrolling, button remaps, drag gestures, per-app profiles, pointer tuning |
| [Wallpaper](./wallpaper.md) | Static and live wallpapers, library, rotation, `multibit-live` |
| [Awake](./awake.md) | Keep-awake sessions and triggers (Amphetamine feature set): display/closed-display/screen saver/drive-alive options |
| [Equalizer](./equalizer.md) | System-wide equalizer reading the Equalizer APO configuration language: filters, graphic EQ, convolution, VST, loudness, relay between devices |
| [Cleaner](./cleaner.md) | Disk cleanup, project-artifact purge, installer sweep, disk usage analysis |
| [Ports & Stats](./ports-and-stats.md) | Port manager and performance snapshot modules (overview) |
| [UI](./ui.md) | Qt 6 / QML client structure and daemon connection |
| [Platform Support](./platform-support.md) | What works on macOS, Windows, Linux; permissions; store/sandbox constraints |
| [Development Guide](./development-guide.md) | Dev commands, troubleshooting, contributing |
| [Packaging](./packaging.md) | Release artifacts, how they are built and what was verified |
| [Roadmap](./roadmap.md) | What is not built yet |

## Quick Start

```bash
cargo build --workspace
./target/debug/multibitd &        # daemon
./target/debug/multibit stats     # CLI client
cmake -S ui -B build-ui -DCMAKE_PREFIX_PATH=/opt/homebrew && cmake --build build-ui
./build-ui/multibit-ui            # QML client
cmake -S live -B live/build -DCMAKE_PREFIX_PATH=/opt/homebrew && cmake --build live/build   # live wallpaper renderer (put next to multibitd)
```

## AI Agent Note

If you are an AI agent modifying code in this repository, read [Architecture](./architecture.md) before making significant changes. Any change to the protocol, a module, an OS backend or the UI must update the corresponding wiki page. See `AGENTS.md` for the full wiki-first rule.

## Documentation Philosophy

- **For contributors:** `docs/wiki/` is the source of truth; `CHANGELOG.md` records individual fixes.
- **For AI agents:** every method, crate and platform limitation is documented here with precise names and paths.
- **Wiki sync:** edit `docs/wiki/*.md` and open a PR. The CI workflow (`.github/workflows/sync-wiki.yml`) mirrors changes to the GitHub Wiki automatically.

## See Also

- [GitHub Wiki](https://github.com/skepjandi/multibit/wiki)
- [CHANGELOG.md](../../CHANGELOG.md)
- [AGENTS.md](../../AGENTS.md)
