#!/usr/bin/env bash
# Builds dist/MultiBit-<version>-macos-<arch>.dmg: MultiBit.app with the UI, the daemon, the
# CLI, the live-wallpaper renderer and the menu bar helper inside (Contents/MacOS), Qt deployed by macdeployqt, ad-hoc
# signed. Run from the repo root after building the Rust workspace and both Qt projects:
#   cargo build --release --workspace
#   cmake -S ui   -B build-ui      -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_PREFIX_PATH=$(brew --prefix)
#   cmake -S live -B live/build    -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_PREFIX_PATH=$(brew --prefix)
#   cmake -S menubar -B menubar/build -G Ninja -DCMAKE_BUILD_TYPE=Release   # menu bar helper, system frameworks only
#   cmake --build build-ui && cmake --build live/build && cmake --build menubar/build && scripts/package-macos.sh
set -euo pipefail

VERSION="${VERSION:-0.0.4}"
ARCH="${ARCH:-$(uname -m)}"
[ "$ARCH" = "arm64" ] || [ "$ARCH" = "x86_64" ] || { echo "unsupported arch $ARCH" >&2; exit 1; }
RUST_BIN="${RUST_BIN:-${CARGO_TARGET_DIR:-target}/release}"
UI_BIN="${UI_BIN:-build-ui/multibit-ui}"
LIVE_BIN="${LIVE_BIN:-live/build/multibit-live}"
MENUBAR_BIN="${MENUBAR_BIN:-menubar/build/multibit-menubar}"
QT_BINS="${QT_BINS:-$(qmake6 -query QT_INSTALL_BINS)}"
DIST=dist
APP="$DIST/stage/MultiBit.app"
NAME="MultiBit-$VERSION-macos-$ARCH"

for f in "$RUST_BIN/multibitd" "$RUST_BIN/multibit" "$UI_BIN" "$LIVE_BIN" "$MENUBAR_BIN"; do
  [ -x "$f" ] || { echo "missing build output: $f" >&2; exit 1; }
done

rm -rf "$DIST/stage" "$DIST/$NAME.dmg"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$UI_BIN" "$APP/Contents/MacOS/multibit-ui"
cp "$LIVE_BIN" "$APP/Contents/MacOS/multibit-live"
# Links only system frameworks (AppKit, ScreenCaptureKit, ...): nothing to deploy. The daemon finds it
# next to itself and supervises it; it is covered by the ad-hoc signature below.
cp "$MENUBAR_BIN" "$APP/Contents/MacOS/multibit-menubar"
cp "$RUST_BIN/multibitd" "$RUST_BIN/multibit" "$APP/Contents/MacOS/"
cp assets/logo/multibit.icns "$APP/Contents/Resources/multibit.icns"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist.in > "$APP/Contents/Info.plist"

# Deploy Qt for both Qt executables; -qmldir lets macdeployqt find the QML modules they import.
"$QT_BINS/macdeployqt" "$APP" -qmldir=ui/qml -qmldir=live/qml \
  -executable="$APP/Contents/MacOS/multibit-live"

# macdeployqt copies every plugin it finds for the imported modules, including ones whose Qt
# framework it did not deploy (virtual keyboard, SVG, ...). Delete any bundled plugin or library
# that depends on a framework missing from Contents/Frameworks; the app never loads them, and a
# dangling @rpath dependency only produces errors. Repeat until nothing more is removed.
prune_dangling() {
  local removed=1
  while [ "$removed" = 1 ]; do
    removed=0
    while IFS= read -r f; do
      file -b "$f" | grep -q "Mach-O" || continue
      for dep in $(otool -L "$f" 2>/dev/null | awk '/@rpath\/Qt[A-Za-z0-9]*\.framework/{print $1}'); do
        fw=${dep#@rpath/}; fw=${fw%%/*}
        if [ ! -d "$APP/Contents/Frameworks/$fw" ]; then
          echo "pruning $(basename "$f") (needs missing $fw)"
          rm -f "$f"; removed=1; break
        fi
      done
    done < <(find "$APP/Contents/PlugIns" "$APP/Contents/Resources" -type f \( -name '*.dylib' -o -name '*.so' \) 2>/dev/null)
  done
}
prune_dangling
# Symlinks that pointed at pruned files would fail strict signature verification.
find "$APP" -type l ! -exec test -e {} \; -print -delete

# The bundle runs only on macOS versions every bundled binary supports: record the highest
# `minos` found, so Info.plist never promises more than the Qt build we deployed.
MINOS=$(find "$APP" -type f \( -perm -u+x -o -name '*.dylib' \) -exec sh -c \
  'file -b "$1" | grep -q "Mach-O" && otool -l "$1" 2>/dev/null | awk "/LC_BUILD_VERSION/{f=1} f&&/minos/{print \$2; exit}"' _ {} \; \
  | sort -t. -k1,1n -k2,2n | tail -1)
[ -n "$MINOS" ] || MINOS=13.0
/usr/libexec/PlistBuddy -c "Set :LSMinimumSystemVersion $MINOS" "$APP/Contents/Info.plist"
echo "minimum macOS: $MINOS"

# Ad-hoc signature: required for arm64 to run modified binaries; NOT a Developer ID signature,
# so Gatekeeper still asks the user to confirm on first launch (see README.txt in the DMG).
codesign --force --deep --sign - "$APP"
# An ad-hoc signature's default designated requirement is the binary's hash, which changes with
# every build; macOS privacy permissions (Accessibility, Input Monitoring, Screen Recording) are
# bound to that requirement, so each upgrade would show the old switch as on while denying the new
# binary. Pin the requirement to the identifier instead, so a grant survives upgrades. Our own
# executables are signed first, then the bundle (without --deep, which would redo them).
sign_stable() {
  codesign --force --sign - --identifier "$1" -r="designated => identifier \"$1\"" "$2"
}
ID=io.github.skepjandi.multibit
sign_stable "$ID.daemon"  "$APP/Contents/MacOS/multibitd"
sign_stable "$ID.menubar" "$APP/Contents/MacOS/multibit-menubar"
sign_stable "$ID.live"    "$APP/Contents/MacOS/multibit-live"
sign_stable "$ID.cli"     "$APP/Contents/MacOS/multibit"
sign_stable "$ID"         "$APP"
codesign --verify --deep --strict "$APP"

# DMG layout: the app, an Applications link, and a short README.
mkdir -p "$DIST/stage/dmg"
cp -R "$APP" "$DIST/stage/dmg/"
ln -s /Applications "$DIST/stage/dmg/Applications"
cat > "$DIST/stage/dmg/README.txt" <<TXT
MultiBit $VERSION for macOS $MINOS or later ($ARCH)

1. Drag MultiBit.app to Applications.
2. First launch: this build is signed ad hoc, not with an Apple Developer ID, so macOS blocks it.
   Right-click MultiBit.app > Open > Open, or run:
       xattr -dr com.apple.quarantine /Applications/MultiBit.app
3. The first launch walks you through the permissions MultiBit needs (Accessibility, Input
   Monitoring, Screen Recording). The app starts its own daemon (multibitd) when it opens.
4. Menu bar manager (hide/show menu bar items): the daemon starts the bundled helper
   multibit-menubar on demand. Window titles in its item list and item images need Screen
   Recording (System Settings > Privacy & Security > Screen & System Audio Recording); moving
   and clicking items needs Accessibility. Quitting MultiBit (daemon) stops the helper, which
   returns every hidden item to the menu bar.

Command line tools live inside the app:
   /Applications/MultiBit.app/Contents/MacOS/multibit ping

If you run another tiling window manager (AeroSpace, Amethyst, yabai) quit it first.
TXT
hdiutil create -quiet -volname "MultiBit $VERSION" -srcfolder "$DIST/stage/dmg" -ov -format UDZO "$DIST/$NAME.dmg"

# Standalone CLI + daemon for people who do not want the app.
CLI="multibit-$VERSION-macos-$ARCH-cli"
mkdir -p "$DIST/stage/$CLI"
cp "$RUST_BIN/multibitd" "$RUST_BIN/multibit" "$MENUBAR_BIN" LICENSE "$DIST/stage/$CLI/"
tar -C "$DIST/stage" -czf "$DIST/$CLI.tar.gz" "$CLI"

( cd "$DIST" && shasum -a 256 "$NAME.dmg" "$CLI.tar.gz" > "$NAME.sha256" )
rm -rf "$DIST/stage"
ls -la "$DIST"
