#!/usr/bin/env bash
# The Linux host's windows, as the window manager sees them, with real input
# (tools/linux/winprobe): size limits of the app's window and of a Window element, a
# frameless window, a dialog and a modal one.
#
#   cargo build -p winprobe && tools/linux/window-test.sh [wayland|x11]...
set -uo pipefail
cd "$(dirname "$0")/../.."
if [ "${1:-}" != --inside ]; then
    [ -x target/debug/winprobe ] || { echo "window-test.sh: build winprobe first" >&2; exit 2; }
    [ $# -gt 0 ] || set -- wayland x11
    out="$(mktemp -d)"
    trap 'rm -rf "$out"' EXIT
    failed=0
    for b in "$@"; do
        x11=()
        [ "$b" = x11 ] && x11=(--x11)
        echo "== $b"
        timeout 240 tools/linux/headless.sh "${x11[@]}" -- "$0" --inside "$b" "$out" 2>"$out/bus.log" || {
            failed=1
            grep -v dbus-daemon "$out/bus.log" | tail -5
        }
    done
    exit $failed
fi

b="$2" out="$3"
if [ "$b" = wayland ]; then x=(python3 -I tools/linux/input.py --wayland); else x=(python3 -I tools/linux/input.py); fi

target/debug/winprobe --backend "$b" > "$out/app.log" 2>&1 &
p=$!
trap 'kill $p 2>/dev/null' EXIT
sleep 4

failures=0
seen=0
mark() { seen=$(wc -l < "$out/app.log"); }
check() { # name, command...
    local name="$1"
    shift
    if "$@"; then
        echo "ok   $name"
    else
        echo "FAIL $name: $(tools/linux/wm.sh | tr '\n' ' ')"
        failures=$((failures + 1))
    fi
}
logged() { tail -n "+$((seen + 1))" "$out/app.log" | grep -qF -- "$1"; }
quiet() { ! logged "$1"; }
# a window's field: 1 title, 2 "x y w h", 3 type, 4 transient for, 5 monitor, 6 focused
field() { tools/linux/wm.sh | awk -F'|' -v t="$1" -v f="$2" '$1 == t { print $f; exit }'; }
there() { [ -n "$(field "$1" 2)" ]; }
gone() { [ -z "$(field "$1" 2)" ]; }
size() { field "$1" 2 | awk '{ print $3 "x" $4 }'; }
sized() { local s; s="$(size "$1")"; [ "$s" = "$2x$3" ]; }
typed() { [ "$(field "$1" 3)" = "$2" ]; }
owned() { [ "$(field "$1" 4)" = "$2" ]; }
# a click inside a window's content, the content's top left being 0,0
click_in() { # title, x, y, the content's height
    local r
    read -r -a r <<< "$(field "$1" 2)"
    "${x[@]}" click $((r[0] + $2)) $((r[1] + r[3] - $4 + $3)) sleep 0.6
}
# the frame's height over the content's: the title bar (0 for none)
bar() { local r; read -r -a r <<< "$(field "$1" 2)"; echo $((r[3] - $2)); }
# A Window element's dp are 0.8 px here (Theme.desktopScale, as DIL's desktop apps are);
# the manifest's sizes are px. The main window is a column of 160 x 40 dp buttons.
main() { click_in WinProbe 80 "$1" 400; }
button_limits=32 button_frameless=72 button_dialog=112 button_modal=152 button_tap=192
# a child's button is in its middle: 260 x 160 dp
close_child() { click_in "$1" 104 64 128; }

# (clear of the dock, which the X11 session draws wide)
tools/linux/wm.sh move WinProbe 300 150
sleep 1
top=$(bar WinProbe 400)

# --- size limits: the manifest's min_size for the app's window
tools/linux/wm.sh resize WinProbe 100 100
sleep 1.5
check "the app's window stops at the manifest's min_size" sized WinProbe 360 $((300 + top))
tools/linux/wm.sh resize WinProbe 500 $((400 + top))
sleep 1.5

# --- and a Window element's: 300x220, at least 240x180, at most 400x300 dp
main $button_limits
sleep 1.5
check "the Limits window opens at its size" there Limits
t=$(bar Limits 176)
tools/linux/wm.sh resize Limits 50 50
sleep 1.5
check "it stops at its minimum" sized Limits 192 $((144 + t))
tools/linux/wm.sh resize Limits 900 700
sleep 1.5
check "and at its maximum" sized Limits 320 $((240 + t))
# closed by its title bar's button
read -r -a r <<< "$(field Limits 2)"
bx=$((r[0] + r[2] - 18)) by=$((r[1] + t / 2))
"${x[@]}" move $((bx - 40)) $by sleep 0.3 move $bx $by sleep 0.5 click $bx $by sleep 1.2
check "its close button closes it" gone Limits

# --- frameless: no title bar around it
main $button_frameless
sleep 1.5
check "a frameless window is exactly its content" sized Bare 208 128
tools/linux/screen.sh "$out/bare.png" > /dev/null 2>&1
close_child Bare
check "and closes from inside" gone Bare

# --- a dialog belongs to the app's window
main $button_dialog
sleep 1.5
# X11 has a window type for it; Wayland on GNOME 46 has only the parent, checked next
[ "$b" = x11 ] && check "a dialog is a dialog to the window manager" typed Dialog 3
check "that belongs to the app's window" owned Dialog WinProbe
close_child Dialog
check "and closes" gone Dialog

# --- modal: the app's window takes nothing until it closes
mark
main $button_tap
sleep 0.5
check "the tap button works" logged "probe: tap 1"
main $button_modal
sleep 1.5
check "a modal window belongs to the app's window" owned Modal WinProbe
tools/linux/screen.sh "$out/modal.png" > /dev/null 2>&1
echo "     (modal window type: $(field Modal 3))"
tools/linux/wm.sh move Modal 850 500
sleep 1
mark
main $button_tap
check "the window under a modal one takes no clicks" quiet "probe: tap 2"
"${x[@]}" key Control_L+j sleep 0.8
check "and no shortcuts" quiet "probe: main shortcut"
close_child Modal
sleep 0.8
check "it closes" gone Modal
mark
main $button_tap
sleep 0.5
check "then the app's window takes clicks again" logged "probe: tap 2"
"${x[@]}" key Control_L+j sleep 0.8
check "and shortcuts" logged "probe: main shortcut"

kill "$p" 2>/dev/null
wait "$p"
rc=$?
[ $rc = 0 ] && echo "ok   the app ends cleanly" || { echo "FAIL the app ended with $rc"; failures=$((failures + 1)); }
[ -n "${RDIL_KEEP:-}" ] && cp "$out/app.log" "$out"/*.png "$RDIL_KEEP"/ 2>/dev/null
[ $failures = 0 ]
