#!/usr/bin/env bash
# The Linux host against another application, with real input, in a private compositor:
# drag and drop in, out, within and between windows, and big pastes and copies, on Wayland
# and on X11; on Wayland also the file picker portal, dark mode and single instance. Uses
# the probe app (tools/linux/probe), peer.py and input.py.
#
#   cargo build -p linuxprobe && tools/linux/host-test.sh [wayland|x11]...
set -uo pipefail
cd "$(dirname "$0")/../.."
if [ "${1:-}" != --inside ]; then
    [ -x target/debug/linuxprobe ] || { echo "host-test.sh: build linuxprobe first" >&2; exit 2; }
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
export GDK_BACKEND="$b"
if [ "$b" = wayland ]; then
    # positions are the frames', their title bars 37 px
    x=(python3 -I tools/linux/input.py --wayland)
    T=37
else
    x=(python3 -I tools/linux/input.py)
    T=0
fi
at() { echo "$1 $(($2 + T))"; }
app=(--window LinuxProbe) peer=(--window Peer) second=(--window Second)

target/debug/linuxprobe --backend "$b" > "$out/app.log" 2>&1 &
p=$!
sleep 3
python3 -I tools/linux/peer.py window 90 > "$out/peer.log" 2>&1 &
q=$!
trap 'kill $p $q 2>/dev/null' EXIT
sleep 3
# the three windows clear of each other: mutter places a new window where it likes (GNOME
# 50's centres each one, on top of the last), and the checks below need them apart, the app's
# blue chip at 215,190 once restored
if [ "$b" = wayland ]; then
    tools/linux/wm.sh move LinuxProbe 150 110
    tools/linux/wm.sh move Second 660 480
    tools/linux/wm.sh move Peer 980 110
    sleep 1.5
else
    # and on X11 all three are clear of the dock, which that session draws wide and
    # which covers what is under it
    tools/linux/wm.sh move LinuxProbe 280 130
    tools/linux/wm.sh move Second 820 450
    tools/linux/wm.sh move Peer 840 110
    sleep 1.5
fi

failures=0
# expect NAME FILE PATTERN: the pattern is in what the log gained
seen_app=0 seen_peer=0
expect() {
    local name="$1" file="$2" pattern="$3" from
    if [ "$file" = app ]; then from=$seen_app; else from=$seen_peer; fi
    if tail -n "+$((from + 1))" "$out/$file.log" | grep -qF -- "$pattern"; then
        echo "ok   $name"
    else
        echo "FAIL $name: no '$pattern' from the $file"
        failures=$((failures + 1))
    fi
}
mark() { seen_app=$(wc -l < "$out/app.log"); seen_peer=$(wc -l < "$out/peer.log"); }
drag() { "${x[@]}" "$@" sleep 0.5 up 1 sleep 1; }

# in the peer's own coordinates: its content starts below its title bar on both
mark
drag "${peer[@]}" move 120 97 down 1 "${app[@]/--window/window}" glide $(at 240 120) glide $(at 230 130)
expect "a file URI dropped in from another app" app "main area files=/etc/hostname"
mark
drag "${app[@]}" move $(at 60 40) down 1 glide $(at 100 80) window Peer glide 120 217
expect "text dragged out to another app" peer "dropped text/plain;charset=utf-8 b'Hello from DIL"
mark
drag "${app[@]}" move $(at 60 40) down 1 glide $(at 100 80) glide $(at 240 140)
expect "text dragged onto our own DropArea" app "main area text=Hello from DIL"
mark
drag "${app[@]}" move $(at 220 40) down 1 glide $(at 260 80) window Second glide $(at 128 80)
expect "a file dragged to our second window" app "dropped on the second window"
mark
drag "${app[@]}" move $(at 220 40) down 1 glide $(at 260 80) window Peer glide 120 217
expect "a file URI dragged out" peer "dropped text/uri-list b'file:///etc/hostname"
mark
drag "${app[@]}" move $(at 60 40) down 1 glide $(at 100 80) glide $(at 460 400)
expect "a drag let go over nothing ends" app "text chip active=false"

mark
"${x[@]}" "${app[@]}" move $(at 339 163) wheel down 3 sleep 2
expect "the wheel scrolls down" app "probe: scrolled down"
mark
"${x[@]}" "${app[@]}" move $(at 339 163) wheel up 8 sleep 2
expect "and back up" app "probe: scrolled to the top"

mark
"${x[@]}" "${peer[@]}" click 120 217 sleep 0.3 key b sleep 0.5
"${x[@]}" "${second[@]}" click $(at 100 80) sleep 0.3 window LinuxProbe click $(at 100 300) sleep 0.5 key Control_L+v sleep 3
expect "600000 bytes pasted from another app" app "text length 600000"
mark
"${x[@]}" "${app[@]}" key Control_L+a key Control_L+c sleep 1
"${x[@]}" "${peer[@]}" click 120 217 sleep 0.3 key g sleep 2
expect "600000 bytes copied to another app" peer "text (600000, "

# The desktop's services over D-Bus. On Wayland only: the X11 session's window manager is
# not the shell the portals' dialogs open on.
if [ "$b" = wayland ]; then
    kill "$q" 2>/dev/null
    sleep 1
    mark
    "${x[@]}" "${app[@]}" click $(at 288 35) sleep 5
    # (GNOME 50's chooser completes the path on the first Return and opens it on the second;
    # GTK's took the first, and the second then reaches the app, harmlessly)
    "${x[@]}" key Control_L+l sleep 0.5 type /etc/hostname sleep 0.5 key Return sleep 1 key Return sleep 3
    expect "a file picked in the portal's Open dialog" app "probe: picked /etc/hostname"
    mark
    "${x[@]}" "${app[@]}" click $(at 288 35) sleep 4
    "${x[@]}" key Escape sleep 3
    expect "the dialog cancelled" app "probe: pick rejected"
    # An input method composing: the private session's own ibus, and its Ctrl+Shift+U,
    # which types a code point through a preedit.
    if command -v ibus-daemon > /dev/null; then
        ibus-daemon --panel disable > "$out/ibus.log" 2>&1 &
        sleep 3
        "${x[@]}" "${app[@]}" click $(at 100 300) sleep 0.3 key Control_L+a key BackSpace sleep 1
        mark
        "${x[@]}" "${app[@]}" key Control_L+Shift_L+u sleep 0.3 type 3b1 sleep 1.5
        if tail -n "+$((seen_app + 1))" "$out/app.log" | grep -q "text length"; then
            echo "FAIL composing wrote into the field before the commit"
            failures=$((failures + 1))
        else
            echo "ok   composing does not write into the field yet"
        fi
        mark
        "${x[@]}" "${app[@]}" key space sleep 1.5
        expect "and the composed character is committed" app "probe: text length 1"
    fi
    # Maximised and back, with a second window open: the blue chip is where it belongs
    # (a frame drawn into a buffer of the old size would leave it elsewhere).
    blue() {
        tools/linux/screen.sh "$out/shot.png" >/dev/null 2>&1
        if python3 -I -c 'import sys; from PIL import Image
r, g, b = Image.open(sys.argv[1]).convert("RGB").getpixel((int(sys.argv[2]), int(sys.argv[3])))
sys.exit(0 if b > 180 and r < 90 else 1)' "$out/shot.png" "$2" "$3"; then
            echo "ok   $1"
        else
            echo "FAIL $1: no chip at $2,$3"
            failures=$((failures + 1))
        fi
    }
    tools/linux/wm.sh maximize LinuxProbe
    sleep 3
    blue "drawn at the maximised size" 90 90
    tools/linux/wm.sh unmaximize LinuxProbe
    sleep 3
    blue "drawn at the restored size" 215 190
    mark
    # (writes the private session's own settings: never run outside headless.sh)
    [ -n "${RDIL_HEADLESS_TMP:-}" ] && gsettings set org.gnome.desktop.interface color-scheme prefer-dark
    sleep 2
    expect "dark mode followed" app "system theme: dark"
    if timeout 15 target/debug/linuxprobe /etc/hostname > "$out/second.log" 2>&1 && ! grep -q "first frame" "$out/second.log"; then
        echo "ok   a second launch hands over and exits"
    else
        echo "FAIL a second launch did not hand over"
        failures=$((failures + 1))
    fi
fi

kill "$p" 2>/dev/null
wait "$p"
rc=$?
[ $rc = 0 ] && echo "ok   the app ends cleanly" || { echo "FAIL the app ended with $rc"; failures=$((failures + 1)); }
[ $failures = 0 ]
