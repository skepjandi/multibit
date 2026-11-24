#!/bin/bash
# Live smoke test for the menu bar helper. Starts the helper with isolated state, exercises the
# core protocol methods, verifies the control status items through CGWindowList, then SIGTERMs it.
# Briefly changes the real menu bar (control items appear/collapse); always ends expanded + removed.
# usage: test/smoke.sh [path/to/openwindow-menubar]    (default /tmp/mb-NativeCore/openwindow-menubar)
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
BIN="${1:-/tmp/mb-NativeCore/openwindow-menubar}"
CALL="$HERE/ow-menubar-call.py"
TMP="$(mktemp -d /tmp/mb-smoke.XXXXXX)"
mkdir -p /tmp/mb-locks
export OPENWINDOW_MENUBAR_SOCKET="$TMP/menubar.sock"
export OPENWINDOW_MENUBAR_DATA_DIR="$TMP/data"
export OPENWINDOW_MENUBAR_LOGIN_DIR="$TMP/login"
export OPENWINDOW_MENUBAR_DRY_RUN=1
PASS=0; FAIL=0; PID=""

until mkdir /tmp/mb-locks/live 2>/dev/null; do sleep 2; done
cleanup() {
    [ -n "$PID" ] && kill -9 "$PID" 2>/dev/null
    rmdir /tmp/mb-locks/live 2>/dev/null
    rm -rf "$TMP"
}
trap cleanup EXIT

ok()   { PASS=$((PASS+1)); echo "ok   - $1"; }
bad()  { FAIL=$((FAIL+1)); echo "FAIL - $1 :: ${2:-}"; }
call() { "$CALL" "$@" 2>&1; }
expect() { # name, reply, substring
    case "$2" in *"$3"*) ok "$1";; *) bad "$1" "wanted [$3] in [$2]";; esac
}
windows() { "$TMP/windows"; }   # layer x y w h name (window owner is Control Centre; matched by autosave name)

cc -o "$TMP/windows" "$HERE/windows.c" -framework CoreGraphics -framework CoreFoundation || { echo "cannot build windows helper"; exit 2; }

"$BIN" --version | grep -q "openwindow-menubar" && ok "--version" || bad "--version"

"$BIN" & PID=$!
for _ in $(seq 50); do [ -S "$OPENWINDOW_MENUBAR_SOCKET" ] && break; sleep 0.1; done
[ -S "$OPENWINDOW_MENUBAR_SOCKET" ] && ok "socket created" || { bad "socket created"; exit 1; }
sleep 1

# single instance
"$BIN" >/dev/null 2>&1; [ $? -eq 1 ] && ok "second instance refuses (exit 1)" || bad "second instance refuses"

r=$(call menubar.status); expect "status version" "$r" '"version":"0.0.1"'
expect "status running" "$r" '"running":true'
expect "status hidden collapsed by default" "$r" '"hidden":{"expanded":false}'
expect "status has display" "$r" '"menu_bar_height"'

r=$(call nope.method); expect "unknown method" "$r" 'unknown method: nope.method'
r=$(printf 'garbage\n' | python3 -c "
import socket,sys,os
s=socket.socket(socket.AF_UNIX); s.connect(os.environ['OPENWINDOW_MENUBAR_SOCKET']); s.sendall(sys.stdin.read().encode()); print(s.recv(4096).decode().strip())")
expect "invalid json" "$r" '"id":0,"error":"invalid request'

# status item windows exist at the status layer (25) and the collapsed divider is huge
W=$(windows); N=$(echo "$W" | awk '$1==25' | wc -l | tr -d ' ')
[ "$N" -ge 2 ] && ok "control items present at status layer ($N windows)" || bad "control items at status layer" "$W"
BIG=$(echo "$W" | awk '$1==25 && $4>5000' | wc -l | tr -d ' ')
[ "$BIG" -ge 1 ] && ok "collapsed divider is huge" || bad "collapsed divider is huge" "$W"

r=$(call menubar.show); expect "show hidden" "$r" '"expanded":true'
sleep 0.5; W=$(windows); BIG=$(echo "$W" | awk '$1==25 && $4>5000' | wc -l | tr -d ' ')
[ "$BIG" -eq 0 ] && ok "expanded divider is small" || bad "expanded divider is small" "$W"
r=$(call menubar.hide); expect "hide hidden" "$r" '"expanded":false'
sleep 0.5; W=$(windows); BIG=$(echo "$W" | awk '$1==25 && $4>5000' | wc -l | tr -d ' ')
[ "$BIG" -ge 1 ] && ok "collapsed again" || bad "collapsed again" "$W"
r=$(call menubar.toggle '{"section":"hidden"}'); expect "toggle" "$r" '"expanded":true'
r=$(call menubar.toggle); expect "toggle back" "$r" '"expanded":false'
r=$(call menubar.show '{"section":"always_hidden"}'); expect "always-hidden disabled error" "$r" 'always-hidden section is disabled'
r=$(call menubar.show '{"section":"visible"}'); expect "visible section error" "$r" 'visible section cannot'
r=$(call menubar.show '{"section":"bogus"}'); expect "bad section error" "$r" 'invalid section'

r=$(call menubar.settings.set '{"always_hidden_enabled":true}'); expect "enable always-hidden" "$r" '"always_hidden_enabled":true'
sleep 0.5; N=$(windows | awk '$1==25' | wc -l | tr -d ' ')
[ "$N" -ge 3 ] && ok "three control items with always-hidden ($N)" || bad "three control items" "$(windows)"
r=$(call menubar.show '{"section":"always_hidden"}'); expect "show always-hidden" "$r" '"expanded":true'
r=$(call menubar.status); expect "always-hidden implies hidden expanded" "$r" '"hidden":{"expanded":true}'
r=$(call menubar.hide '{"section":"hidden"}'); r=$(call menubar.status); expect "hiding hidden collapses always-hidden" "$r" '"always_hidden":{"expanded":false}'
call menubar.settings.set '{"always_hidden_enabled":false}' >/dev/null

# settings
r=$(call menubar.settings.get); expect "settings get" "$r" '"rehide_strategy":"timed"'
r=$(call menubar.settings.set '{"icon":"logo","appearance":{"shadow":true}}'); expect "settings set valid" "$r" '"icon":"logo"'
[ -s "$OPENWINDOW_MENUBAR_DATA_DIR/menubar.json" ] && ok "menubar.json written" || bad "menubar.json written"
r=$(call menubar.settings.set '{"bogus":1}'); expect "unknown key rejected" "$r" 'unknown setting: bogus'
r=$(call menubar.settings.set '{"appearance":{"tint":{"color":"red"}}}'); expect "bad colour rejected" "$r" '#RRGGBB'
r=$(call menubar.settings.set '{"hover_delay_ms":999999}'); expect "clamped" "$r" '"hover_delay_ms":5000'
call menubar.settings.set '{"icon":"dot"}' >/dev/null; call menubar.settings.set '{"icon":"ellipsis"}' >/dev/null; call menubar.settings.set '{"icon":"chevron"}' >/dev/null

r=$(call menubar.divider_icons.toggle); expect "divider icons toggle" "$r" '"visible":false'
r=$(call menubar.divider_icons.toggle); expect "divider icons toggle back" "$r" '"visible":true'
r=$(call menubar.app_menus.toggle); expect "app menus toggle" "$r" '"hidden":false'
r=$(call menubar.app_menus.toggle); expect "app menus toggle back" "$r" '"hidden":true'

r=$(call menubar.spacing.apply '{"spacing":4,"padding":5}'); expect "spacing dry-run" "$r" '"dry_run":true'
expect "spacing values" "$r" '"NSStatusItemSpacing":4'
r=$(call menubar.spacing.apply '{"spacing":40}'); expect "spacing validation" "$r" 'between 0 and 16'
r=$(call menubar.spacing.reset); expect "spacing reset dry-run" "$r" '"delete"'

call menubar.settings.set '{"launch_at_login":true}' >/dev/null
r=$(call menubar.status); expect "login dry-run reported" "$r" '"last_action":"would_install"'
[ ! -e "$TMP/login" ] && ok "login dry-run writes nothing" || bad "login dry-run writes nothing"
call menubar.settings.set '{"launch_at_login":false}' >/dev/null

# a bad settings file does not crash a fresh helper
kill -TERM "$PID"; for _ in $(seq 40); do kill -0 "$PID" 2>/dev/null || break; sleep 0.1; done
kill -0 "$PID" 2>/dev/null && bad "SIGTERM exits" || ok "SIGTERM exits"
[ ! -e "$OPENWINDOW_MENUBAR_SOCKET" ] && ok "socket removed on exit" || bad "socket removed on exit"
N=$(windows | awk '$1==25' | wc -l | tr -d ' ')
[ "$N" -eq 0 ] && ok "control items gone" || bad "control items gone" "$(windows)"
PID=""

echo '{ broken' > "$OPENWINDOW_MENUBAR_DATA_DIR/menubar.json"
"$BIN" 2>/dev/null & PID=$!
for _ in $(seq 50); do [ -S "$OPENWINDOW_MENUBAR_SOCKET" ] && break; sleep 0.1; done
r=$(call menubar.status); expect "corrupt settings reported" "$r" '"settings_error":"'
kill -TERM "$PID"; wait "$PID" 2>/dev/null; PID=""

echo "passed=$PASS failed=$FAIL"
[ "$FAIL" -eq 0 ]
