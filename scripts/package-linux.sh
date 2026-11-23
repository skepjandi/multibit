#!/usr/bin/env bash
# Build dist/openwindow-<ver>-linux-x86_64-cli.tar.gz (openwindowd + openwindow only) in a container.
# A full Qt bundle (UI + live wallpaper) is not produced in v0.0.1. CONTAINER_ENGINE=docker to override podman.
# On a non-x86 host the x86_64 binaries are cross-compiled and NOT executed; the native build is smoke-tested instead.
set -euo pipefail
SRC="$(cd "$(dirname "$0")/.." && pwd)"
VER=0.0.1
NAME="openwindow-$VER-linux-x86_64-cli"
CT=${CONTAINER_ENGINE:-podman}
IMG=openwindow-linux-cli
mkdir -p "$SRC/dist"

# Copy the sources (no target, build dirs, dist, .git) into a clean context; never build in a bind mount.
CTX=$(mktemp -d); trap 'rm -rf "$CTX"' EXIT
tar -C "$SRC" --exclude=./target --exclude=./build-ui --exclude=./live/build --exclude=./dist \
    --exclude=./.git --exclude=./.worktrees -cf - . | tar -C "$CTX" -xf -
$CT build -f "$SRC/packaging/linux/Dockerfile" -t "$IMG" "$CTX"

$CT rm -f openwindow-cli >/dev/null 2>&1 || true
$CT run --name openwindow-cli -i -e NAME=$NAME -e VER=$VER "$IMG" bash -s <<'RUN' | tee "$SRC/dist/linux-cli-verify.log"
set -uo pipefail
R=/pkg/$NAME; mkdir -p $R /tmp/rt; chmod 700 /tmp/rt
cp /out/x86_64/openwindowd /out/x86_64/openwindow $R/; cp /src/LICENSE $R/
cat > $R/README.txt <<'README'
OpenWindow 0.0.1 - Linux x86_64 command-line package (glibc >= 2.35). No GUI in this package.
Contents: openwindowd (daemon), openwindow (CLI), LICENSE.
Run:  ./openwindowd &      then      ./openwindow ping        (also: tiling status, windows, call <method> '<json>')
Window management: X11 (EWMH, XWayland clients too), Hyprland (IPC socket) and Sway (i3-ipc socket).
GNOME/KDE Wayland expose no protocol to manage other clients' windows: only XWayland windows are visible there.
Global hotkeys work on X11 only; on Hyprland/Sway bind keys to `openwindow tiling ...` (docs/wiki/linux-backend.md).
Unsigned build. It was cross-compiled in a container and has NOT been run on any x86_64 machine or Linux desktop.
The Qt UI and live-wallpaper renderer are not part of this release.
README
chmod 755 $R/openwindowd $R/openwindow
echo "### x86_64 (NOT executed): file / readelf"
for b in openwindowd openwindow; do file $R/$b; readelf -d $R/$b | grep NEEDED | tr '\n' ' '; echo
  echo -n "max GLIBC symbol version: "; readelf -V $R/$b | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1; done
cd /pkg && tar --owner=0 --group=0 -czf /pkg/$NAME.tar.gz $NAME && ls -l /pkg/$NAME.tar.gz
if [ "$(uname -m)" != x86_64 ]; then
  echo "### native $(uname -m) smoke test (same sources, executed)"
  export XDG_RUNTIME_DIR=/tmp/rt; N=/out/native
  $N/openwindowd >/tmp/d.log 2>&1 & sleep 2
  for c in "ping" "call stats.snapshot" "call processes.list '{\"limit\":3}'" "call ports.list" "call downloads.settings" \
           "call wallpaper.live.scenes" "tiling status" "hotkeys status"; do
    echo "\$ openwindow $c"; eval "timeout 20 $N/openwindow $c" 2>&1 | head -c 600; echo " [rc=${PIPESTATUS[0]}]"; done
  kill %1; echo "--- daemon log"; head -5 /tmp/d.log
fi
RUN
$CT cp openwindow-cli:/pkg/$NAME.tar.gz "$SRC/dist/$NAME.tar.gz"
$CT rm -f openwindow-cli >/dev/null
(cd "$SRC/dist" && shasum -a 256 $NAME.tar.gz > $NAME.tar.gz.sha256)
ls -l "$SRC/dist/$NAME.tar.gz"
