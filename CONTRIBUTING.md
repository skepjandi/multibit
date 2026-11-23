# Contributing to OpenWindow

Thank you for your interest in contributing!

## Development setup

Prerequisites: Rust stable (1.80+), Qt 6.5+ (LGPL, Quick + Network), CMake 3.21+, Ninja, Git. Full steps are in [docs/wiki/setup.md](docs/wiki/setup.md).

```bash
git clone https://github.com/skepjandi/openwindow.git
cd openwindow
cargo build --workspace
cmake -S ui -B build-ui -G Ninja -DCMAKE_PREFIX_PATH=<qt prefix> && cmake --build build-ui
```

## Workflow

1. Fork, then create a branch from `main` (`feat/...`, `fix/...`, `docs/...`).
2. Make the change with tests. OS-specific code must say which OS it was verified on.
3. Run before pushing:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
4. Add a `CHANGELOG.md` entry; update `docs/wiki/` for architecture-level changes.
5. Open a pull request using the template.

## Licensing

OpenWindow is MIT licensed. Do not copy code from GPL projects (several reference projects are GPL-3.0). Qt must stay dynamically linked and limited to LGPL modules.

Contributors using AI agents: see [AGENTS.md](AGENTS.md).
