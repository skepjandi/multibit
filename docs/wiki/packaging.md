# Packaging and Releases

> How the release artifacts are built and what was verified for each. Scripts: `scripts/package-macos.sh`, `scripts/package-windows.sh`, `scripts/package-linux.sh` (+ `packaging/linux/Dockerfile`). Output goes to `dist/` (gitignored).

Versions: the Rust workspace (`Cargo.toml`), `ui/CMakeLists.txt` and `live/CMakeLists.txt` share one version; `openwindow ping` reports it. Tag releases `vX.Y.Z`.

## Artifacts (v0.0.1)

| File | Contents | Built how | Verified |
|---|---|---|---|
| `OpenWindow-0.0.1-macos-arm64.dmg` | `OpenWindow.app` (UI + `openwindowd` + `openwindow` + `openwindow-live`, Qt deployed), README | `package-macos.sh` on macOS 26 / Apple silicon, Homebrew Qt 6.12 | Mounted DMG, copied the app, `codesign --verify --deep --strict` passes, no `/opt/homebrew` references, launched with `open`, window shown, daemon auto-started, live wallpaper at desktop layer from inside the bundle |
| `openwindow-0.0.1-macos-arm64-cli.tar.gz` | `openwindowd`, `openwindow` | same | same binaries as the app |
| `openwindow-0.0.1-windows-x86_64.zip` | `openwindowd.exe`, `openwindow.exe` (no GUI) | `package-windows.sh`: MinGW cross-compile from macOS | Run under Wine 11: IPC over the named pipe, stats, processes, downloads, wallpaper methods, hotkey registration, window enumeration and tiling of two Wine windows. **Not run on real Windows.** |
| `openwindow-0.0.1-linux-x86_64.tar.gz` | UI, daemon, CLI, live renderer, bundled Qt 6.8 | `package-linux.sh`: podman, Ubuntu 22.04 (glibc 2.35) | See `docs/wiki/linux-backend.md` and the release notes. Containers only, no real desktop. |

## Limits of these builds

- **Unsigned.** macOS is signed ad hoc (required for arm64 to run) but not notarised: first launch needs right-click > Open or `xattr -dr com.apple.quarantine`. Windows SmartScreen warns. A Developer ID certificate and notarisation are not set up.
- **macOS minimum version is 26.0** because Homebrew's Qt 6.12 is built for it; `package-macos.sh` reads the real minimum from the bundled binaries and writes it to `Info.plist`. Intel Macs and older macOS need a Qt build targeting them (not produced here).
- **No Windows GUI or live-wallpaper renderer yet**; they need a Windows Qt toolchain (CI).
- `macdeployqt` over-deploys plugins; the script prunes ones whose framework is missing (virtual keyboard, PDF, 3D scene plugins). The bundle is ~150 MB.
- The app starts `openwindowd` (found next to its executable) if none answers; quitting the app leaves the daemon running. Set `OPENWINDOW_NO_AUTOSTART=1` to disable.
- CI (`.github/workflows/ci.yml`) builds all three OSes but could not run when this release was cut (account billing); a release workflow does not exist yet.

## Licences shipped

`LICENSE` (MIT), IBM Plex fonts (SIL OFL 1.1, in the app), Qt under LGPL-3.0 (dynamically linked; replaceable; source at https://download.qt.io).
