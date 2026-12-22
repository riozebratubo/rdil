#!/usr/bin/env bash
# The pointer takes the shape a MouseArea asks for, in the app host and in the preview
# (tools/linux/winprobe's screen). X11, where the server can be asked which cursor shows.
#
#   cargo build -p winprobe && tools/linux/cursor-test.sh
set -uo pipefail
cd "$(dirname "$0")/../.."
if [ "${1:-}" != --inside ]; then
    [ -x target/debug/winprobe ] || { echo "cursor-test.sh: build winprobe first" >&2; exit 2; }
    out="$(mktemp -d)"
    trap 'rm -rf "$out"' EXIT
    timeout 300 tools/linux/headless.sh --x11 -- "$0" --inside "$out" 2>"$out/bus.log" || {
        grep -v dbus-daemon "$out/bus.log" | tail -5
        exit 1
    }
    exit 0
fi

out="$2"
x=(python3 -I tools/linux/input.py)
screen="$PWD/tools/linux/winprobe/winprobe.dil"
tools/preview.sh --files "$screen" --no-font --build-only > "$out/build.log" 2>&1 || { tail -30 "$out/build.log"; exit 1; }
failures=0
over() { # who, window title, x, y, the cursor's name
    local got
    "${x[@]}" --window "$2" move "$3" "$4" sleep 1
    got="$(python3 -I tools/linux/cursor.py | cut -d' ' -f1)"
    if [ "$got" = "$5" ]; then
        echo "ok   $1: $5"
    else
        echo "FAIL $1: the cursor is '$got', not '$5'"
        failures=$((failures + 1))
    fi
}

# The arrow is the parent's cursor (the glyph rdil, as DIL, leaves to it): whatever the
# window manager puts on the root, "default" under mutter, "left_ptr" under openbox. It is
# read from an empty corner of the screen, before any window opens.
"${x[@]}" move 1270 790 sleep 0.5
arrow="$(python3 -I tools/linux/cursor.py | cut -d' ' -f1)"
[ -n "$arrow" ] || { echo "FAIL the root window's cursor has no name"; exit 1; }
target/debug/winprobe --backend x11 > "$out/app.log" 2>&1 &
p=$!
trap 'kill $p 2>/dev/null' EXIT
sleep 4
# 0.8 px a dp
over "app host, over the MouseArea" WinProbe 80 226 hand2
over "app host, off it" WinProbe 300 226 "$arrow"
over "app host, back over it" WinProbe 80 226 hand2
kill $p
wait $p

# the device screen: zoom 0.23 of the preset's 1220 px, 450 dpi (2.8125 px a dp)
tools/preview.sh --files "$screen" --no-font --no-build -- --backend x11 --device 0 --zoom 0.23 --no-panel > "$out/preview.log" 2>&1 &
p=$!
sleep 6
at() { python3 -c "print(round(12 + $1 * 2.8125 * 0.23), round(12 + ($2 + 46) * 2.8125 * 0.23))"; } # (+ the status bar)
# shellcheck disable=SC2046
over "preview, over the MouseArea" rdil-preview $(at 60 282) hand2
# shellcheck disable=SC2046
over "preview, off it" rdil-preview $(at 300 282) "$arrow"
[ -n "${RDIL_KEEP:-}" ] && cp "$out"/*.log "$RDIL_KEEP"/ 2>/dev/null
[ $failures = 0 ]
