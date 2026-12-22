#!/usr/bin/env bash
# The Mac's system pieces (D91), unattended: sysprobe's tray (its status item's menu read and
# pressed), an AppBarWindow docked at the bottom and moved to the top (and the work area a
# menu opens in kept off it), the Dock's progress in each mode, TCC read, and links -- one
# while it runs, one that starts it. What asks the person (notifications, share, the camera)
# is `sys-test.sh --hands`, which runs the probe for a minute with those steps.
#
#   tools/macos/build-macos.sh --project tools/macos/sysprobe --package sysprobe --debug
#   tools/macos/sys-test.sh
set -uo pipefail
cd "$(dirname "$0")/../.."
app="$PWD/out/sysprobe-macos-debug/SysProbe.app"
exe="$app/Contents/MacOS/sysprobe"
log="$HOME/Library/Logs/org.dil.sysprobe/org.dil.sysprobe.log"
[ -x "$exe" ] || { echo "build it first: tools/macos/build-macos.sh --project tools/macos/sysprobe --package sysprobe --debug"; exit 2; }
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app"
failed=0
pass() { echo "  ok   $1"; }
fail() { echo "  FAIL $1"; failed=1; }
expect() {
    if grep -aqF -- "$1" "$log"; then pass "$2"; else fail "$2 (no \"$1\")"; fi
}

if [ "${1:-}" = --hands ]; then
    rm -f "$log"
    echo "== by hand (90 s): at 2 s allow notifications; at 20 s click the notification; at 40 s"
    echo "   look at the share picker by the window's top and close it; at 55 s answer the camera"
    perl -e 'alarm shift; exec @ARGV' 150 "$exe" --hands --stay 90 >/dev/null 2>&1
    grep -a "probe" "$log"
    exit 0
fi

echo "== sysprobe"
rm -f "$log"
( perl -e 'alarm shift; exec @ARGV' 60 "$exe" >/dev/null 2>&1 ) &
sleep 4
open 'rdilsysprobe://hello/world?x=1'
wait
expect 'I/probe: tray menu Some(["Hello", "", "More", "Off"])' "the status item's menu"
expect "I/dil: probe: tray triggered hello" "a menu item pressed reaches onTriggered"
expect "I/dil: probe: tray triggered deep" "...and one in a submenu"
expect "I/probe: taskbar available true" "Dil.taskbarProgress is available"
expect "I/probe: dock Normal 40 view true" "the Dock tile shows 40 %"
expect "I/probe: dock Indeterminate view true" "...indeterminate"
expect "I/probe: dock Error view true" "...an error"
expect "I/probe: dock None view false" "...and the plain icon again"
expect "I/probe: tcc camera" "TCC read"
expect "I/probe: photo can true" "the camera is offered (CAMERA)"
expect "I/dil: probe: bar docked 0," "the bar docked at the bottom"
# docked again under the menu bar: its y a few dp from the top, well above the bottom one's
top_y=$(grep -a "probe: bar docked y" "$log" | tail -1 | sed 's/.* y //')
if [ -n "$top_y" ] && [ "$top_y" -lt 100 ]; then pass "...and moved to the top (y $top_y dp)"; else fail "...and moved to the top (y '$top_y')"; fi
expect "I/dil: probe: link rdilsysprobe://hello/world?x=1" "a link reaches the running app"
expect "I/probe: done" "the script ran to its end"
# the work area a menu opens in: the screen's visible frame less the top bar's strip
wa=$(grep -a "work area Some" "$log" | sed -E 's/.*work area Some\(\([-0-9.]+, [-0-9.]+, [0-9.]+, ([0-9.]+)\)\) screen visible Some\(\([0-9.]+, [0-9.]+, [0-9.]+, ([0-9.]+)\)\).*/\1 \2/')
if [ -n "$wa" ] && awk -v a="${wa% *}" -v b="${wa#* }" 'BEGIN { exit !(b - a > 20) }'; then pass "the work area leaves the bar out ($wa)"; else fail "the work area leaves the bar out ($wa)"; fi

echo "== a link that starts it"
rm -f "$log"
open 'rdilsysprobe://launched'
for _ in $(seq 1 30); do sleep 1; pgrep -qx sysprobe || break; done
expect "I/dil: inbound: link rdilsysprobe://launched (launch)" "the launch link is the one that started it"
expect "I/dil: probe: link rdilsysprobe://launched" "...and reaches the Inbound element"

[ "$failed" = 0 ] && echo "all passed" || echo "FAILED"
exit "$failed"
