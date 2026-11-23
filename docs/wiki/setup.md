# Setup

> Prerequisites, clone, build, and run.

## Prerequisites

- **Rust** stable, 1.80+ (`rustc --version`)
- **Qt** 6.5+ with Quick and Network (`qmake6 -query QT_VERSION`) — LGPL build, dynamically linked
- **CMake** 3.21+ and **Ninja**
- **Git** 2.30+
- Linux only: a desktop session; X11 for window management (see [Platform Support](./platform-support.md))

## Clone and build

```bash
git clone https://github.com/skepjandi/openwindow.git
cd openwindow
cargo build --workspace
cmake -S ui -B build-ui -G Ninja -DCMAKE_PREFIX_PATH=/opt/homebrew   # use your Qt prefix
cmake --build build-ui
cmake -S live -B live/build -G Ninja -DCMAKE_PREFIX_PATH=/opt/homebrew   # live wallpaper renderer
cmake --build live/build
cp live/build/openwindow-live target/debug/    # the daemon looks next to its own executable first
```

## Run

```bash
./target/debug/openwindowd           # daemon; Ctrl-C or SIGTERM to stop
./target/debug/openwindow ping       # CLI: {"version": "0.1.0"}
./build-ui/openwindow-ui             # QML UI; reconnects every 3 s if the daemon is down
```

Only one daemon runs per user: a second `openwindowd` exits with "another openwindowd is already running". A socket file left behind by a crashed daemon is removed on the next start.

## Environment variables

| Variable | Effect |
|----------|--------|
| `XDG_RUNTIME_DIR` | Preferred base directory for the socket (Linux) |
| `TMPDIR` | Fallback base directory (macOS per-user temp dir) |

No secrets or API keys are required.
