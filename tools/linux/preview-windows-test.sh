#!/usr/bin/env bash
# The preview's Window elements and drags under real input, on the host probe's screen
# (tools/linux/probe): a window of its own, drops from another app, drags out and between
# windows, big pastes and copies, closing a window, reload, Escape.
#
#   tools/linux/headless.sh [--x11] -- tools/linux/preview-windows-test.sh [--x11]
#
# Opens windows and drives the pointer: only inside headless.sh, never on your desktop.
set -uo pipefail
cd "$(dirname "$0")/../.."
[ -n "${RDIL_HEADLESS_TMP:-}" ] || { echo "run it inside tools/linux/headless.sh" >&2; exit 2; }
if [ "${1:-}" = --x11 ]; then
    b=x11 T=0
    x=(python3 -I tools/linux/input.py)
else
    b=wayland T=37 # positions are the frames', their title bars 37 px
    x=(python3 -I tools/linux/input.py --wayland)
fi
export GDK_BACKEND="$b"
at() { echo "$1 $(($2 + T))"; }
app=(--window rdil-preview) peer=(--window Peer) second=(--window Second)

work="$PWD/target/preview-windows"
rm -rf "$work"
mkdir -p "$work"
screen=(--files "$PWD/tools/linux/probe/linuxprobe.dil" --no-font)
tools/preview.sh "${screen[@]}" --build-only > "$work/build.log" 2>&1 || { tail -30 "$work/build.log"; exit 1; }
# the private session's own input method service (its files are in the private folders)
if [ "$b" = wayland ] && command -v ibus-daemon > /dev/null; then
    ibus-daemon --panel disable > "$work/ibus.log" 2>&1 &
    sleep 2
fi
# zoom 0.23: the whole device fits the private session's work area, so no window manager
# resizes the preview and moves what is clicked
tools/preview.sh "${screen[@]}" --no-build -- --backend "$b" --device 0 --zoom 0.23 --no-panel --log-input > "$work/app.log" 2>&1 &
p=$!
for _ in $(seq 1 60); do grep -q 'Window "Second" opened' "$work/app.log" && break; sleep 0.5; done
sleep 2
python3 -I tools/linux/peer.py window 120 > "$work/peer.log" 2>&1 &
q=$!
trap 'kill $p $q 2>/dev/null' EXIT
sleep 3

failures=0
seen_app=0 seen_peer=0
expect() { # name, app|peer, what the log gained
    local name="$1" file="$2" pattern="$3" from
    if [ "$file" = app ]; then from=$seen_app; else from=$seen_peer; fi
    if tail -n "+$((from + 1))" "$work/$file.log" | grep -qF -- "$pattern"; then
        echo "ok   $name"
    else
        echo "FAIL $name: no '$pattern' from the $file"
        failures=$((failures + 1))
    fi
}
check() { # name, command...
    local name="$1"
    shift
    if "$@" > /dev/null 2>&1; then
        echo "ok   $name"
    else
        echo "FAIL $name"
        failures=$((failures + 1))
    fi
}
mark() { seen_app=$(wc -l < "$work/app.log"); seen_peer=$(wc -l < "$work/peer.log"); }
drag() { "${x[@]}" "$@" sleep 0.5 up 1 sleep 1; }
window_there() { "${x[@]}" --window "$1" where; }
window_gone() { ! window_there "$1"; }
# a window to a place of its own, by its title bar (where one first appears varies)
park() { # name, x of a point on its title bar, where on the screen
    "${x[@]}" --window "$1" move "$2" "$((T == 0 ? -17 : 17))" down 1 sleep 0.2 screen glide "$3" "$4" up 1 sleep 0.8
}

check "a Window element is a window of its own" window_there Second
# the preview to the left, the other two clear of it (mutter's X11 starts it there; its
# Wayland puts it anywhere, and openbox in the middle)
park rdil-preview 60 160 60
park Second 60 950 440
park Peer 60 600 200
tools/linux/screen.sh "$work/open.png" > /dev/null 2>&1

mark
drag "${peer[@]}" move 120 97 down 1 window rdil-preview glide $(at 90 120) glide $(at 143 138)
expect "a file URI dropped in from another app" app "probe: main area files=/etc/hostname"
mark
drag "${app[@]}" move $(at 63 70) down 1 glide $(at 90 120) window Peer glide 120 217
expect "text dragged out to another app" peer "dropped text/plain;charset=utf-8 b'Hello from DIL"
mark
drag "${app[@]}" move $(at 63 70) down 1 glide $(at 90 110) glide $(at 143 138)
expect "text dragged onto the device's own DropArea" app "probe: main area text=Hello from DIL"
mark
drag "${app[@]}" move $(at 153 70) down 1 glide $(at 180 120) window Second glide $(at 104 65)
expect "a file dragged to the second window" app "probe: dropped on the second window"
mark
drag "${app[@]}" move $(at 153 70) down 1 glide $(at 180 120) window Peer glide 120 217
expect "a file URI dragged out" peer "dropped text/uri-list b'file:///etc/hostname"
mark
drag "${app[@]}" move $(at 63 70) down 1 glide $(at 90 120) glide $(at 180 450)
expect "a drag let go over nothing ends" app "probe: text chip active=false"

mark
"${x[@]}" "${peer[@]}" click 120 217 sleep 0.3 key b sleep 0.5
"${x[@]}" "${second[@]}" click $(at 104 65) sleep 0.3 window rdil-preview click $(at 109 257) sleep 0.5 key Control_L+v sleep 3
expect "600000 bytes pasted from another app" app "probe: text length 600000"
mark
"${x[@]}" "${app[@]}" key Control_L+a key Control_L+c sleep 1
"${x[@]}" "${peer[@]}" click 120 217 sleep 0.3 key g sleep 2
expect "600000 bytes copied to another app" peer "text (600000, "

# an input method composing into the preview: Wayland, as in the app host. ibus' own
# Ctrl+Shift+U types a code point through a preedit.
if [ "$b" = wayland ] && command -v ibus-daemon > /dev/null; then
    "${x[@]}" "${app[@]}" click $(at 109 257) sleep 0.3 key Control_L+a key BackSpace sleep 1
    mark
    "${x[@]}" "${app[@]}" key Control_L+Shift_L+u sleep 0.3 type 3b1 sleep 1
    tools/linux/screen.sh "$work/preedit.png" > /dev/null 2>&1
    check "composing does not write into the field yet" sh -c "! tail -n +$((seen_app + 1)) '$work/app.log' | grep -q 'text length'"
    "${x[@]}" "${app[@]}" key space sleep 1
    expect "and the composed character is committed" app "probe: text length 1"
fi

kill "$q" 2>/dev/null
sleep 1
tools/linux/screen.sh "$work/close.png" > /dev/null 2>&1
# the window's close button, at the right of its title bar (the window is 207 wide)
y=$((T == 0 ? -18 : 18))
# libdecor's buttons want the pointer to have arrived before it presses
"${x[@]}" "${second[@]}" move 150 "$y" sleep 0.3 move 189 "$y" sleep 0.5 click 189 "$y" sleep 1.5
check "its close button closes it" window_gone Second
window_gone Second > /dev/null 2>&1 || tools/linux/screen.sh "$work/still-open.png" > /dev/null 2>&1
mark
"${x[@]}" "${app[@]}" click $(at 126 450) sleep 0.3 key F5
for _ in $(seq 1 120); do tail -n "+$((seen_app + 1))" "$work/app.log" | grep -q 'Window "Second" opened' && break; sleep 0.5; done
expect "F5 reloads" app "reloaded in"
expect "and the Window is opened again" app 'Window "Second" opened'
sleep 1
# it opens wherever the window manager says, maybe over the preview
park Second 60 950 440
mark
"${x[@]}" "${app[@]}" click $(at 126 450) sleep 0.3 key Escape
for _ in $(seq 1 50); do kill -0 $p 2>/dev/null || break; sleep 0.2; done
if kill -0 $p 2>/dev/null; then
    echo "FAIL Escape closes the preview"
    tools/linux/screen.sh "$work/escape.png" > /dev/null 2>&1
    failures=$((failures + 1))
else
    check "Escape closes the preview, with its windows" wait $p
fi
echo "$failures failure(s); logs and pictures in $work"
exit "$failures"
