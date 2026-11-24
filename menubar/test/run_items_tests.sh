#!/bin/bash
# Builds and runs the Items tests with plain clang (no CMake needed):
#   1. items_logic_test: pure logic, always safe.
#   2. items_live_test: creates dummy status items with ow-fixture and exercises enumeration,
#      capture, click and move against them ONLY. Takes the shared live lock (one helper/session
#      at a time on this Mac); pass --logic-only to skip it.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${OUT:-/tmp/mb-items-test}"
mkdir -p "$OUT"
FLAGS=(-std=c++17 -fobjc-arc -Wall -Wextra -Wno-unused-parameter -I "$ROOT/src")
clang++ "${FLAGS[@]}" -c "$ROOT/src/ItemsLogic.mm" -o "$OUT/ItemsLogic.o"
clang++ "${FLAGS[@]}" "$ROOT/test/items_logic_test.mm" "$OUT/ItemsLogic.o" -framework Cocoa -o "$OUT/items_logic_test"
"$OUT/items_logic_test"
[[ "${1:-}" == "--logic-only" ]] && exit 0
clang++ "${FLAGS[@]}" -c "$ROOT/src/Items.mm" -o "$OUT/Items.o"
clang++ -fobjc-arc -framework Cocoa "$ROOT/test/fixture.mm" -o "$OUT/ow-fixture"
clang++ "${FLAGS[@]}" "$ROOT/test/items_live_test.mm" "$OUT/Items.o" "$OUT/ItemsLogic.o" \
    -framework Cocoa -framework ApplicationServices -framework ScreenCaptureKit -o "$OUT/items_live_test"
mkdir -p /tmp/mb-locks
until mkdir /tmp/mb-locks/live 2>/dev/null; do sleep 2; done
trap 'rmdir /tmp/mb-locks/live; pkill -f "$OUT/ow-fixture" || true' EXIT
perl -e 'alarm 120; exec @ARGV' "$OUT/items_live_test" "$OUT/ow-fixture"
