# Packaging and Releases

> How the release artifacts are built and what was verified for each. Scripts: `scripts/package-macos.sh`, `scripts/package-windows.sh`, `scripts/package-linux.sh` (+ `packaging/linux/Dockerfile`). Output goes to `dist/` (gitignored).

Versions: the Rust workspace (`Cargo.toml`), `ui/CMakeLists.txt` and `live/CMakeLists.txt` share one version; `multibit ping` reports it. Tag releases `vX.Y.Z`.

## Artifacts (v0.0.1)

| File | Contents | Built how | Verified |
|---|---|---|---|
| `MultiBit-0.0.1-macos-arm64.dmg` | `MultiBit.app` (UI + `multibitd` + `multibit` + `multibit-live`, Qt deployed), README | `package-macos.sh` on macOS 26 / Apple silicon, Homebrew Qt 6.12 | Mounted DMG, copied the app, `codesign --verify --deep --strict` passes, no `/opt/homebrew` references, launched with `open`, window shown, daemon auto-started, live wallpaper at desktop layer from inside the bundle |
| `multibit-0.0.1-macos-arm64-cli.tar.gz` | `multibitd`, `multibit` | same | same binaries as the app |
| `multibit-0.0.1-windows-x86_64.zip` | `multibitd.exe`, `multibit.exe` (no GUI) | `package-windows.sh`: MinGW cross-compile from macOS | Run under Wine 11: IPC over the named pipe, stats, processes, downloads, wallpaper methods, hotkey registration, window enumeration and tiling of two Wine windows. **Not run on real Windows.** |
| `multibit-0.0.1-linux-x86_64-cli.tar.gz` | `multibitd`, `multibit` (no GUI, no live renderer) | `package-linux.sh`: cross-compiled to x86_64 from a native arm64 Ubuntu 22.04 container (glibc 2.35 baseline) | The same sources built natively for aarch64 in that container were **executed**: ping, stats, processes, ports, downloads, wallpaper scenes, tiling and hotkeys status. The x86_64 binaries were checked only with `file`/`readelf` (needs glibc <= 2.35) and **never executed**. No X11/Wayland desktop was available. |

## Menu bar helper

`scripts/package-macos.sh` also copies `multibit-menubar` (built from `menubar/`, `MENUBAR_BIN` overrides the path) into `MultiBit.app/Contents/MacOS` and into the CLI tarball. This was added after v0.0.1 and **the packaged build has not been run yet**; the v0.0.1 release artifacts do not contain it.

## Limits of these builds

- **Unsigned.** macOS is signed ad hoc (required for arm64 to run) but not notarised: first launch needs right-click > Open or `xattr -dr com.apple.quarantine`. Windows SmartScreen warns. A Developer ID certificate and notarisation are not set up.
- **macOS minimum version is 26.0** because Homebrew's Qt 6.12 is built for it; `package-macos.sh` reads the real minimum from the bundled binaries and writes it to `Info.plist`. Intel Macs and older macOS need a Qt build targeting them (not produced here).
- **No Windows or Linux GUI and no live-wallpaper renderer on those OSes in 0.0.1.** A full Linux Qt bundle was attempted but not produced: `rustc` segfaults under qemu amd64 emulation (no Rosetta in the podman VM) and the Qt toolchain needs ~15 GB of build space, which exhausted the build machine's disk. The right fix is CI runners (or a real x86_64 host) rather than emulation.
- `macdeployqt` over-deploys plugins; the script prunes ones whose framework is missing (virtual keyboard, PDF, 3D scene plugins). The bundle is ~150 MB.
- The app starts `multibitd` (found next to its executable) if none answers; quitting the app leaves the daemon running. Set `MULTIBIT_NO_AUTOSTART=1` to disable.
- CI (`.github/workflows/ci.yml`) builds all three OSes but could not run when this release was cut (account billing); a release workflow does not exist yet. Releases are built by hand with the scripts above and attached with `gh release create`; the in-app updater ([Updates](./update.md)) depends on the macOS file names `MultiBit-<version>-macos-<arch>.dmg` and `.sha256`.

## Licences shipped

`LICENSE` (MIT), IBM Plex fonts (SIL OFL 1.1, in the app), Qt under LGPL-3.0 (dynamically linked; replaceable; source at https://download.qt.io).
