# Development Guide

> Dev commands, troubleshooting, and contributing.

## Common commands

| Command | Description |
|---------|-------------|
| `cargo build --workspace` | Build daemon, CLI and libraries |
| `cargo test --workspace` | Run all Rust tests |
| `cargo fmt --all` | Format |
| `cargo clippy --workspace --all-targets -- -D warnings` | Lint (must be clean) |
| `cmake -S ui -B build-ui -G Ninja -DCMAKE_PREFIX_PATH=<qt>` | Configure UI |
| `cmake --build build-ui` | Build UI |
| `./target/debug/openwindow <ping\|stats\|ports\|windows\|kill PID>` | Talk to the daemon |
| `./target/debug/openwindow tiling <enable\|disable\|status\|focus DIR\|swap DIR\|workspace N\|move-to-workspace N\|layout NAME\|toggle-float>` | Drive the tiling window manager |

## Adding a daemon method

1. Add the name to `protocol::method` and a branch in `Service::dispatch` (`crates/openwindow-core`).
2. Put the logic in the owning module crate, with a test.
3. Add a CLI subcommand in `crates/openwindow-cli/src/main.rs` if useful.
4. Update [Daemon Protocol](./daemon-protocol.md) and consume it from `DaemonClient` if the UI needs it.

## Adding an OS backend

Implement `WindowBackend` in `crates/openwindow-platform/src/<os>.rs`, select it in `default_backend()`, and update [Platform Support](./platform-support.md).

## Troubleshooting

| Symptom | Cause / fix |
|---------|-------------|
| `cannot reach openwindowd` | Daemon not running, or `TMPDIR`/`XDG_RUNTIME_DIR` differs between shells |
| `another openwindowd is already running` | Stop the existing daemon |
| UI shows "Daemon offline" | Start the daemon; the UI retries every 3 s |
| Window titles are empty on macOS | Grant Screen Recording to the daemon's host terminal/app |
| `Accessibility permission is required` | Grant Accessibility to the app that launched `openwindowd`, then restart the daemon |
| Windows jump around when tiling is on | Another tiler (AeroSpace, Amethyst, HyprMac) is running; quit it |
| A window is stuck at the bottom-right corner | Daemon died while a workspace was hidden; start the daemon and run `openwindow tiling enable` then `disable` |

When testing tiling by hand, remember it moves every window on the primary display. `openwindow tiling disable` restores them.

## Contributing

See `CONTRIBUTING.md` and `AGENTS.md`: work in a worktree, branch from `main`, open a PR, update the wiki for architecture-level changes and `CHANGELOG.md` for everything else.
