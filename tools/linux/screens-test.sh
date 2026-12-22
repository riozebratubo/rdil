#!/usr/bin/env bash
# The Linux host with two screens (tools/linux/winprobe), on Wayland: the desktop is as
# wide as both, and each window is said to be on the one it is on.
#
#   cargo build -p winprobe && tools/linux/screens-test.sh
#
# (The --x11 session has one screen only: X11 with two is not covered here.)
set -uo pipefail
cd "$(dirname "$0")/../.."
if [ "${1:-}" != --inside ]; then
    [ -x target/debug/winprobe ] || { echo "screens-test.sh: build winprobe first" >&2; exit 2; }
    out="$(mktemp -d)"
    trap 'rm -rf "$out"' EXIT
    timeout 200 tools/linux/headless.sh --monitor 1024x768 -- "$0" --inside "$out" 2>"$out/bus.log" || {
        grep -v dbus-daemon "$out/bus.log" | tail -5
        exit 1
    }
    exit 0
fi

out="$2"
x=(python3 -I tools/linux/input.py --wayland)
target/debug/winprobe --backend wayland > "$out/app.log" 2>&1 &
p=$!
trap 'kill $p 2>/dev/null' EXIT
sleep 4

failures=0
seen=0
mark() { seen=$(wc -l < "$out/app.log"); }
expect() { # name, what the log gained
    if tail -n "+$((seen + 1))" "$out/app.log" | grep -qE -- "$2"; then
        echo "ok   $1"
    else
        echo "FAIL $1: no '$2' in: $(grep probe: "$out/app.log" | tr '\n' ' ')"
        failures=$((failures + 1))
    fi
}
field() { tools/linux/wm.sh | awk -F'|' -v t="$1" -v f="$2" '$1 == t { print $f; exit }'; }
move() { tools/linux/wm.sh move "$@"; sleep 2; }

# 1280 + 1024
expect "the desktop is both screens wide" "probe: desktop 2304"
expect "Dil.application.screens lists the first screen" "probe: screen 0 .+ 0,0 1280x800"
expect "and the second, by index" "probe: screen 1 .+ 1280,0 1024x768"
mark
move WinProbe 1500 150
expect "moved to the second screen, the window says so" "probe: app on .+ x 1280"
mark
move WinProbe 300 150
expect "and back on the first" "probe: app on .+ x 0"
echo "     (the screens: $(grep -oE 'probe: app on .+' "$out/app.log" | sed 's/probe: app on //' | sort -u | tr '\n' ';'))"

# a Window element on the other screen than the app's: the app's own stays where it is
read -r -a r <<< "$(field WinProbe 2)"
"${x[@]}" click $((r[0] + 80)) $((r[1] + r[3] - 400 + 32)) sleep 2
mark
move Limits 1500 300
[ "$(field Limits 5)" = 1 ] && echo "ok   a Window element goes to the second screen" ||
    { echo "FAIL Limits is on monitor $(field Limits 5)"; failures=$((failures + 1)); }
[ "$(field WinProbe 5)" = 0 ] && echo "ok   and the app's window stays" ||
    { echo "FAIL the app's window moved too"; failures=$((failures + 1)); }
sleep 1
kill -0 $p 2>/dev/null && echo "ok   the app is well" || { echo "FAIL the app went away"; failures=$((failures + 1)); }

kill "$p" 2>/dev/null
wait "$p"
rc=$?
[ $rc = 0 ] && echo "ok   the app ends cleanly" || { echo "FAIL the app ended with $rc"; failures=$((failures + 1)); }
[ $failures = 0 ]
