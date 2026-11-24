#!/bin/bash
# Builds and runs the bar/search-panel test against fakes (briefly shows real panels). Usage: bar_test.sh [outdir]
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
OUT="${1:-/tmp/mb-bar-test}"
mkdir -p "$OUT"
clang++ -std=c++17 -x objective-c++ -fobjc-arc -Wall -Wextra -Wno-unused-parameter -DOW_TESTING \
  -I"$HERE/../src" "$HERE/bar_test.mm" "$HERE/../src/IceBar.mm" "$HERE/../src/SearchPanel.mm" \
  -framework Cocoa -framework QuartzCore -o "$OUT/bar_test"
"$OUT/bar_test"
