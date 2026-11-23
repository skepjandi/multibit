#!/usr/bin/env bash
# Cross-builds the Windows daemon and CLI with MinGW and packages
# dist/openwindow-<version>-windows-x86_64.zip. Needs: rustup target x86_64-pc-windows-gnu,
# x86_64-w64-mingw32-gcc (MacPorts `mingw-w64`, or Debian `gcc-mingw-w64-x86-64`), nasm
# (aws-lc-sys, used by rustls) and zip. Run from the repo root.
# GUI note: the Qt app and live-wallpaper renderer are not part of this package.
set -euo pipefail

VERSION="${VERSION:-0.0.1}"
TARGET=x86_64-pc-windows-gnu
OUT="${CARGO_TARGET_DIR:-target}/$TARGET/release"
NAME="openwindow-$VERSION-windows-x86_64"
DIST=dist

export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc
export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++
export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar

cargo build --release --target "$TARGET" -p openwindow-daemon -p openwindow-cli

rm -rf "$DIST/stage-win"; mkdir -p "$DIST/stage-win/$NAME"
for exe in openwindowd.exe openwindow.exe; do
  x86_64-w64-mingw32-strip -o "$DIST/stage-win/$NAME/$exe" "$OUT/$exe"
done
cp LICENSE "$DIST/stage-win/$NAME/"
cat > "$DIST/stage-win/$NAME/README.txt" <<TXT
OpenWindow $VERSION for Windows (x64): daemon and command line only. There is no GUI in this package.

Run:
    openwindowd.exe            (leave it running; it owns window management, downloads, wallpapers, stats)
    openwindow.exe ping
    openwindow.exe tiling enable
    openwindow.exe stats
    openwindow.exe call downloads.add "{\"url\":\"https://example.com/file.zip\"}"
    openwindow.exe --help

Windows SmartScreen will warn because the files are not code-signed: More info > Run anyway.
Controlling elevated (administrator) windows requires running openwindowd.exe as administrator.

Verification: cross-compiled on macOS with MinGW and run under Wine 11 (IPC, stats, processes,
ports, downloads, wallpaper methods, hotkey registration, window enumeration and tiling of two
Wine windows). It has not been run on a real Windows machine.
TXT
( cd "$DIST/stage-win" && zip -qr "../$NAME.zip" "$NAME" )
( cd "$DIST" && shasum -a 256 "$NAME.zip" > "$NAME.sha256" )
rm -rf "$DIST/stage-win"
ls -la "$DIST/$NAME.zip"
