#!/usr/bin/env bash
# Hot reload, N times in a row (DIL's tools/linux/preview-reload-test.sh): edits a string in
# a copy of samples/blank, waits for the preview to rebuild the world and swap it in, and
# checks the reloaded screen's picture changed. Half way it saves a file that does not
# compile and checks the old world stays; a property set at the start must survive it all.
#
#   tools/linux/headless.sh [--x11] -- tools/linux/preview-reload-test.sh [N] [preview options...]
#
# On X11 say --backend x11 too: headless.sh --x11 leaves WAYLAND_DISPLAY set. With
# --renderer vulkan, set DIL_VULKAN_DEVICE=lavapipe (as linux-shots.sh does): on a VM the
# loader's first device is not one that can present.
#
# Opens a window: run it inside headless.sh, not on your desktop. Pictures and the log are
# left in target/reload-test.
set -uo pipefail
rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
n="${1:-20}"
[ $# -gt 0 ] && shift
work="$rust/target/reload-test"
rm -rf "$work"
mkdir -p "$work/app"
cp "$rust/samples/blank/blank.dil" "$work/app/blank.dil"
needle='dTr("Hello from DIL")'
grep -qF "$needle" "$work/app/blank.dil" || { echo "blank.dil no longer has $needle" >&2; exit 1; }
dil="$work/app/blank.dil"
orig="$work/blank.dil.orig"
cp "$dil" "$orig"
edit() { sed "s|$needle|dTr(\"Hello $1\")|" "$orig" > "$dil"; }

"$rust/tools/preview.sh" --app "$work/app" --build-only --no-font > "$work/build.log" 2>&1 || { tail -30 "$work/build.log"; exit 1; }
"$rust/tools/preview.sh" --app "$work/app" --no-build --no-font -- --set taps=3 --shot-each-reload "$work/shot" --exit-after-reloads "$n" "$@" > "$work/preview.log" 2>&1 &
pid=$!
for i in $(seq 1 120); do grep -q "save one to reload" "$work/preview.log" && break; sleep 0.5; done
grep -q "save one to reload" "$work/preview.log" || { echo "the preview did not start"; cat "$work/preview.log"; kill $pid 2>/dev/null; exit 1; }
sleep 1

fail=0 prev=""
for i in $(seq 1 "$n"); do
    if [ "$i" = $((n / 2 + 1)) ]; then
        echo 'Blank : Item { nonsense: }' > "$dil"
        for t in $(seq 1 600); do grep -q "the build failed" "$work/preview.log" && break; sleep 0.2; done
        if grep -q "the build failed" "$work/preview.log" && kill -0 $pid 2>/dev/null; then
            echo "a broken file: reported, the old world still up"
        else
            echo "a broken file: NOT reported, or the preview is gone"; fail=$((fail + 1))
        fi
    fi
    edit "$i"
    shot="$work/shot.$i.bmp"
    for t in $(seq 1 600); do [ -f "$shot" ] && break; kill -0 $pid 2>/dev/null || break; sleep 0.2; done
    if [ ! -f "$shot" ]; then
        if kill -0 $pid 2>/dev/null; then why="still running"; else wait $pid; why="exited with $?"; fi
        echo "reload $i: no picture (the preview $why)"; fail=$((fail + n - i + 1)); break
    fi
    sleep 0.3
    sum="$(md5sum "$shot" | cut -d' ' -f1)"
    secs="$(grep -o 'reloaded in [0-9.]* s' "$work/preview.log" | sed -n "${i}p")"
    if [ -n "$prev" ] && [ "$sum" = "$prev" ]; then
        echo "reload $i: $secs -- the picture did not change"; fail=$((fail + 1))
    else
        echo "reload $i: $secs -- picture changed"
    fi
    prev="$sum"
done
for t in $(seq 1 50); do kill -0 $pid 2>/dev/null || break; sleep 0.2; done
if kill -0 $pid 2>/dev/null; then echo "the preview did not exit after $n reloads"; kill $pid; fail=$((fail + 1)); else wait $pid || { echo "the preview exited with $?"; fail=$((fail + 1)); }; fi
grep -E "would not start|panicked|lost" "$work/preview.log" | head -5
echo "$fail failure(s) in $n reloads"
exit "$fail"
