#!/usr/bin/env bash
# The Mac preview's checks (R12): the device's picture against DIL's own Mac preview, a
# Window element opened in a window of the world's own (centred over the shell's), and hot
# reload N times (tools/macos/preview-reload-test.sh).
#
#   tools/macos/preview-test.sh [N reloads, default 5]
#
# DIL's preview of blank is ../build/macos-blank-x86_64/dil-preview/bin/dil-preview
# (../dil/tools/preview.sh --app samples/blank --build-only); without it that check is skipped.
# Opens windows on the desktop.
set -uo pipefail
rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
root="$(dirname "$rust")"
n="${1:-5}"
work="$rust/target/preview-test"
rm -rf "$work"
mkdir -p "$work"
export PATH="$HOME/.cargo/bin:$PATH"
failed=0
pass() { echo "  ok   $1"; }
fail() { echo "  FAIL $1"; failed=1; }
run() { perl -e 'alarm shift; exec @ARGV' 180 "$@"; }

echo "== blank's device against DIL's preview"
"$rust/tools/preview.sh" --app "$rust/samples/blank" --build-only --no-font >"$work/build.log" 2>&1 || { tail -20 "$work/build.log"; exit 1; }
dilp="$root/build/macos-blank-x86_64/dil-preview/bin/dil-preview"
if [ -x "$dilp" ]; then
    for z in 0.25 0.2; do
        run "$dilp" --no-font-pull --zoom $z --shot "$work/dil.bmp" >/dev/null 2>&1
        RDIL_PREVIEW_FILES="$rust/samples/blank/blank.dil" run "$rust/target/debug/rdil-preview" --no-font-pull --zoom $z --shot "$work/rdil.bmp" >/dev/null 2>&1
        if cmp -s "$work/dil.bmp" "$work/rdil.bmp"; then pass "zoom $z: identical"; else fail "zoom $z: $(python3 -I "$rust/tools/macos/bmpdiff.py" "$work/dil.bmp" "$work/rdil.bmp" | head -1)"; fi
    done
else
    echo "  skip (no $dilp)"
fi

echo "== a Window element in a window of the world's own"
"$rust/tools/preview.sh" --app "$rust/samples/multiwin" --build-only --no-font >"$work/build.log" 2>&1 || { tail -20 "$work/build.log"; exit 1; }
# the Tool window button, at zoom 0.25 (device px)
RDIL_PREVIEW_FILES="$rust/samples/multiwin/multiwin.dil" run "$rust/target/debug/rdil-preview" MultiWin --no-font-pull --zoom 0.25 --tap 220,368 --frames 40 --shot "$work/mw.bmp" >"$work/mw.log" 2>&1
rc=$?
grep -q 'Window "Tool window" opened' "$work/mw.log" && pass "the Tool window opened" || fail "the Tool window did not open"
[ $rc = 0 ] && pass "the preview ended cleanly" || fail "the preview exited with $rc"

echo "== hot reload, $n times"
if "$rust/tools/macos/preview-reload-test.sh" "$n" >"$work/reload.log" 2>&1; then pass "$(tail -1 "$work/reload.log")"; else fail "$(tail -1 "$work/reload.log")"; tail -8 "$work/reload.log" | sed 's/^/       /'; fi

[ $failed = 0 ] && echo "all passed" || echo "FAILED"
exit $failed
