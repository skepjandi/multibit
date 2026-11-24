#!/usr/bin/env bash
# Builds dist/OpenWindow-<version>-macos-<arch>.dmg: OpenWindow.app with the UI, the daemon, the
# CLI, the live-wallpaper renderer and the menu bar helper inside (Contents/MacOS), Qt deployed by macdeployqt, ad-hoc
# signed. Run from the repo root after building the Rust workspace and both Qt projects:
#   cargo build --release --workspace
#   cmake -S ui   -B build-ui      -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_PREFIX_PATH=$(brew --prefix)
#   cmake -S live -B live/build    -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_PREFIX_PATH=$(brew --prefix)
#   cmake -S menubar -B menubar/build -G Ninja -DCMAKE_BUILD_TYPE=Release   # menu bar helper, system frameworks only
#   cmake --build build-ui && cmake --build live/build && cmake --build menubar/build && scripts/package-macos.sh
set -euo pipefail

VERSION="${VERSION:-0.0.1}"
ARCH="${ARCH:-$(uname -m)}"
[ "$ARCH" = "arm64" ] || [ "$ARCH" = "x86_64" ] || { echo "unsupported arch $ARCH" >&2; exit 1; }
RUST_BIN="${RUST_BIN:-${CARGO_TARGET_DIR:-target}/release}"
UI_BIN="${UI_BIN:-build-ui/openwindow-ui}"
LIVE_BIN="${LIVE_BIN:-live/build/openwindow-live}"
MENUBAR_BIN="${MENUBAR_BIN:-menubar/build/openwindow-menubar}"
QT_BINS="${QT_BINS:-$(qmake6 -query QT_INSTALL_BINS)}"
DIST=dist
APP="$DIST/stage/OpenWindow.app"
NAME="OpenWindow-$VERSION-macos-$ARCH"

for f in "$RUST_BIN/openwindowd" "$RUST_BIN/openwindow" "$UI_BIN" "$LIVE_BIN" "$MENUBAR_BIN"; do
  [ -x "$f" ] || { echo "missing build output: $f" >&2; exit 1; }
done

rm -rf "$DIST/stage" "$DIST/$NAME.dmg"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$UI_BIN" "$APP/Contents/MacOS/openwindow-ui"
cp "$LIVE_BIN" "$APP/Contents/MacOS/openwindow-live"
# Links only system frameworks (AppKit, ScreenCaptureKit, ...): nothing to deploy. The daemon finds it
# next to itself and supervises it; it is covered by the ad-hoc signature below.
cp "$MENUBAR_BIN" "$APP/Contents/MacOS/openwindow-menubar"
cp "$RUST_BIN/openwindowd" "$RUST_BIN/openwindow" "$APP/Contents/MacOS/"
cp assets/logo/openwindow.icns "$APP/Contents/Resources/openwindow.icns"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist.in > "$APP/Contents/Info.plist"

# Deploy Qt for both Qt executables; -qmldir lets macdeployqt find the QML modules they import.
"$QT_BINS/macdeployqt" "$APP" -qmldir=ui/qml -qmldir=live/qml \
  -executable="$APP/Contents/MacOS/openwindow-live"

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

# Signing. macOS ties Accessibility / Screen Recording grants to the code signature's designated
# requirement. With an ad-hoc signature (SIGN_IDENTITY="-", the default) that requirement is the
# binary's cdhash, which changes on every build, so a reinstall silently invalidates the user's
# grants while System Settings still shows the toggle on. Sign with a stable identity instead
# (e.g. SIGN_IDENTITY="Apple Development: Your Name (TEAMID)") and the grants survive updates.
# Each executable gets a fixed identifier because a bare executable's default identifier
# includes its hash. Ad hoc builds still need the Gatekeeper step described in README.txt.
SIGN_IDENTITY="${SIGN_IDENTITY:--}"
sign() { codesign --force --sign "$SIGN_IDENTITY" --identifier "$1" "${@:2}"; }
sign io.github.skepjandi.openwindow.daemon "$APP/Contents/MacOS/openwindowd"
sign io.github.skepjandi.openwindow.cli "$APP/Contents/MacOS/openwindow"
sign io.github.skepjandi.openwindow.live "$APP/Contents/MacOS/openwindow-live"
[ -x "$APP/Contents/MacOS/openwindow-menubar" ] && sign io.github.skepjandi.openwindow.menubar "$APP/Contents/MacOS/openwindow-menubar"
# Frameworks and plugins were signed ad hoc by macdeployqt; re-sign them with the same identity.
find "$APP/Contents/Frameworks" "$APP/Contents/PlugIns" "$APP/Contents/Resources/qml" \
  \( -name '*.framework' -o -name '*.dylib' \) -prune -print0 2>/dev/null |
  while IFS= read -r -d '' f; do codesign --force --sign "$SIGN_IDENTITY" "$f"; done
sign io.github.skepjandi.openwindow "$APP"
codesign --verify --deep --strict "$APP"
codesign -d -r- "$APP" 2>&1 | grep designated || true

# DMG layout: the app, an Applications link, and a short README.
mkdir -p "$DIST/stage/dmg"
cp -R "$APP" "$DIST/stage/dmg/"
ln -s /Applications "$DIST/stage/dmg/Applications"
cat > "$DIST/stage/dmg/README.txt" <<TXT
OpenWindow $VERSION for macOS $MINOS or later ($ARCH)

1. Drag OpenWindow.app to Applications.
2. First launch: this build is signed ad hoc, not with an Apple Developer ID, so macOS blocks it.
   Right-click OpenWindow.app > Open > Open, or run:
       xattr -dr com.apple.quarantine /Applications/OpenWindow.app
3. Grant Accessibility (System Settings > Privacy & Security > Accessibility) for window tiling
   and global hotkeys. The app starts its own daemon (openwindowd) when it opens.
4. Menu bar manager (hide/show menu bar items): the daemon starts the bundled helper
   openwindow-menubar on demand. Window titles in its item list and item images need Screen
   Recording (System Settings > Privacy & Security > Screen & System Audio Recording); moving
   and clicking items needs Accessibility. Quitting OpenWindow (daemon) stops the helper, which
   returns every hidden item to the menu bar.

Command line tools live inside the app:
   /Applications/OpenWindow.app/Contents/MacOS/openwindow ping

If you run another tiling window manager (AeroSpace, Amethyst, yabai) quit it first.
TXT
hdiutil create -quiet -volname "OpenWindow $VERSION" -srcfolder "$DIST/stage/dmg" -ov -format UDZO "$DIST/$NAME.dmg"

# Standalone CLI + daemon for people who do not want the app.
CLI="openwindow-$VERSION-macos-$ARCH-cli"
mkdir -p "$DIST/stage/$CLI"
cp "$RUST_BIN/openwindowd" "$RUST_BIN/openwindow" "$MENUBAR_BIN" LICENSE "$DIST/stage/$CLI/"
tar -C "$DIST/stage" -czf "$DIST/$CLI.tar.gz" "$CLI"

( cd "$DIST" && shasum -a 256 "$NAME.dmg" "$CLI.tar.gz" > "$NAME.sha256" )
rm -rf "$DIST/stage"
ls -la "$DIST"
