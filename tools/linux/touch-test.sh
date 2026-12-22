#!/usr/bin/env bash
# Fingers on the Linux host (tools/linux/winprobe), on Wayland: a tap, a swipe that
# scrolls, two fingers pinching. The touches are mutter's, injected beside a screen cast
# on the private session's own pipewire. (X11 has no way here to make touches.)
#
#   cargo build -p winprobe && tools/linux/touch-test.sh
set -uo pipefail
cd "$(dirname "$0")/../.."
if [ "${1:-}" != --inside ]; then
    [ -x target/debug/winprobe ] || { echo "touch-test.sh: build winprobe first" >&2; exit 2; }
    out="$(mktemp -d)"
    trap 'rm -rf "$out"' EXIT
    timeout 200 tools/linux/headless.sh -- "$0" --inside "$out" 2>"$out/bus.log" || {
        grep -v dbus-daemon "$out/bus.log" | tail -5
        exit 1
    }
    exit 0
fi

out="$2"
[ -n "${RDIL_HEADLESS_TMP:-}" ] || exit 2
pipewire > "$out/pipewire.log" 2>&1 &
w=$!
sleep 2
x=(python3 -I tools/linux/input.py --wayland --touch)
target/debug/winprobe --backend wayland > "$out/app.log" 2>&1 &
p=$!
trap 'kill $p $w 2>/dev/null' EXIT
sleep 4

failures=0
seen=0
mark() { seen=$(wc -l < "$out/app.log"); }
expect() { # name, what the log gained
    if tail -n "+$((seen + 1))" "$out/app.log" | grep -qF -- "$2"; then
        echo "ok   $1"
    else
        echo "FAIL $1: no '$2' in: $(tail -n "+$((seen + 1))" "$out/app.log" | grep probe: | tail -3 | tr '\n' ' ')"
        failures=$((failures + 1))
        tools/linux/screen.sh "$out/fail$failures.png" > /dev/null 2>&1
    fi
}
tools/linux/wm.sh move WinProbe 300 150
sleep 1
read -r -a r <<< "$(tools/linux/wm.sh | awk -F'|' '$1 == "WinProbe" { print $2 }')"
# a point of the content, in px (0.8 of a dp)
at() { echo "$((r[0] + $1)) $((r[1] + r[3] - 400 + $2))"; }

mark
"${x[@]}" tap $(at 80 192) sleep 1
expect "a tap presses a button" "probe: tap 1"
mark
"${x[@]}" swipe $(at 390 340) $(at 390 80) sleep 2
expect "a swipe scrolls" "probe: flicked"
mark
"${x[@]}" pinch $(at 160 312) 20 100 sleep 1.5
expect "two fingers are a pinch" "probe: pinch started"
expect "and moving apart scales up" "probe: pinch out"
mark
"${x[@]}" pinch $(at 160 312) 100 20 sleep 1.5
expect "and together, down" "probe: pinch in"

kill "$p" 2>/dev/null
wait "$p"
rc=$?
[ $rc = 0 ] && echo "ok   the app ends cleanly" || { echo "FAIL the app ended with $rc"; failures=$((failures + 1)); }
[ -n "${RDIL_KEEP:-}" ] && cp "$out"/*.log "$out"/*.png "$RDIL_KEEP"/ 2>/dev/null
[ $failures = 0 ]
