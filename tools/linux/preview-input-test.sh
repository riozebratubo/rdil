#!/usr/bin/env bash
# The preview under real input: the device's button, the panel's zoom button, F5 and
# Escape, each checked in what the preview prints.
#
#   tools/linux/headless.sh [--x11] -- tools/linux/preview-input-test.sh [--x11] [preview options...]
#
# --x11 on both: headless.sh leaves WAYLAND_DISPLAY set, so the preview is told its backend.
#
# Opens a window and drives the pointer: run it inside headless.sh, never on your desktop.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rust="$(cd "$here/../.." && pwd)"
[ -n "${RDIL_HEADLESS_TMP:-}" ] || { echo "run it inside tools/linux/headless.sh" >&2; exit 2; }
backend=--wayland bar=37
if [ "${1:-}" = --x11 ]; then
    backend="" bar=0
    shift
    set -- --backend x11 "$@"
fi
work="$rust/target/preview-input"
rm -rf "$work"
mkdir -p "$work"
log="$work/preview.log"

"$rust/tools/preview.sh" --app "$rust/samples/blank" --build-only --no-font > "$work/build.log" 2>&1 || { tail -30 "$work/build.log"; exit 1; }
"$rust/tools/preview.sh" --app "$rust/samples/blank" --no-build --no-font -- --device 0 --zoom 0.25 --log-input "$@" > "$log" 2>&1 &
pid=$!
for i in $(seq 1 120); do grep -q "save one to reload" "$log" && break; sleep 0.5; done
sleep 2
fail=0
check() { # what, pattern
    for t in $(seq 1 100); do grep -qE "$2" "$log" && { echo "ok     $1"; return; }; sleep 0.2; done
    echo "FAILED $1"; fail=$((fail + 1))
}
# the window's own coordinates; on Wayland the title bar is above them
click() { python3 -I "$here/input.py" $backend --window rdil-preview click "$1" "$(($2 + bar))" > "$work/input.log" 2>&1 || cat "$work/input.log"; sleep 0.5; }

# zoom 0.25 of 1220 x 2712: a 305 x 678 device at 12,12, the panel from x 329
click 164 412
check "a click on the device reaches the screen" "press .* -> device"
"$here/screen.sh" "$work/tapped.png" > /dev/null 2>&1
click 545 279
check "a click on the panel stays there" "press .* -> panel"
python3 -I "$here/input.py" $backend --window rdil-preview key F5 > /dev/null
check "F5 rebuilds and reloads" "reloaded in"
check "what was tapped is kept" "reloaded: 1 property kept"
sleep 1
"$here/screen.sh" "$work/after.png" > /dev/null 2>&1
python3 -I "$here/input.py" $backend --window rdil-preview key Escape > /dev/null
for t in $(seq 1 50); do kill -0 $pid 2>/dev/null || break; sleep 0.2; done
if kill -0 $pid 2>/dev/null; then
    echo "FAILED Escape closes the preview"; fail=$((fail + 1)); kill $pid
else
    wait $pid && echo "ok     Escape closes the preview" || { echo "FAILED exit code $?"; fail=$((fail + 1)); }
fi
echo "$fail failure(s); pictures in $work"
exit "$fail"
