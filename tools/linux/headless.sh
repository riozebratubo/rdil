#!/usr/bin/env bash
# Runs a command inside a private headless gnome-shell, so nothing appears on (or can
# upset) the desktop. Everything is private: the session bus, the
# runtime directory and the data, config, cache and state folders -- no service started
# on that bus reaches the real session. The command gets WAYLAND_DISPLAY of that
# compositor; all of it is gone when the command returns. The shell runs in unsafe mode,
# so the command can take a picture of the whole screen (windows, their frames and all)
# with: tools/linux/screen.sh FILE.png
#
# --x11 adds an X server with a window manager, and DISPLAY for it: a rootful Xwayland
# (an ordinary window of the headless compositor) managed by a second gnome-shell --x11,
# or by openbox where the shell has no --x11 (GNOME 50 on).
# (The compositor's own Xwayland waits for services a private session does not have, and
# never answers.) Its windows are placed within its own work area, below that shell's bar.
#
#   tools/linux/headless.sh [--x11] [--size WxH] [--monitor WxH]... [--log FILE] -- command...
#
# --monitor adds a screen to the headless compositor (not to the --x11 server, which has
# the one).
set -uo pipefail
if [ -z "${RDIL_HEADLESS_TMP:-}" ]; then
    command -v gnome-shell >/dev/null || { echo "headless.sh: no gnome-shell" >&2; exit 2; }
    tmp="$(mktemp -d)"
    mkdir -m 700 "$tmp/run"
    here="$(cd "$(dirname "$0")" && pwd)"
    trap '"$here/kill-session.sh" "$tmp" >/dev/null; rm -rf "$tmp" 2>/dev/null' EXIT
    env -u WAYLAND_DISPLAY -u DISPLAY -u XAUTHORITY -u GNOME_KEYRING_CONTROL -u SSH_AUTH_SOCK \
        RDIL_HEADLESS_TMP="$tmp" XDG_RUNTIME_DIR="$tmp/run" XDG_DATA_HOME="$tmp/data" \
        XDG_CONFIG_HOME="$tmp/config" XDG_CACHE_HOME="$tmp/cache" XDG_STATE_HOME="$tmp/state" \
        XDG_SESSION_TYPE=wayland dbus-run-session -- "$0" "$@"
    exit
fi
tmp="$RDIL_HEADLESS_TMP"
x11=0 size=1280x800 log='' monitors=()
while [ $# -gt 0 ]; do
    case "$1" in
        --x11) x11=1; shift ;;
        --size) size="$2"; shift 2 ;;
        --monitor) monitors+=(--virtual-monitor "$2"); shift 2 ;;
        --log) log="$2"; shift 2 ;;
        --) shift; break ;;
        *) break ;;
    esac
done
[ $# -gt 0 ] || { echo "headless.sh: no command" >&2; exit 2; }
name=rdil-headless
[ -n "$log" ] || log="$tmp/compositor.log"
pids=()
trap 'for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; wait 2>/dev/null' EXIT
gnome-shell --headless --unsafe-mode "--wayland-display=$name" --virtual-monitor "$size" "${monitors[@]}" --no-x11 > "$log" 2>&1 &
pids+=($!)
for _ in $(seq 1 80); do [ -S "$XDG_RUNTIME_DIR/$name" ] && break; sleep 0.25; done
[ -S "$XDG_RUNTIME_DIR/$name" ] || { echo "headless.sh: gnome-shell did not start:" >&2; tail -20 "$log" >&2; exit 2; }
sleep 3
# what the bus starts on demand (the portals) needs to know where the compositor is
WAYLAND_DISPLAY="$name" XDG_CURRENT_DESKTOP=GNOME dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP >/dev/null 2>&1
display=''
if [ $x11 = 1 ]; then
    command -v Xwayland >/dev/null || { echo "headless.sh: no Xwayland" >&2; exit 2; }
    n=9
    while [ -e "/tmp/.X11-unix/X$n" ] || [ -e "/tmp/.X$n-lock" ]; do n=$((n + 1)); done
    display=":$n"
    WAYLAND_DISPLAY="$name" Xwayland "$display" -geometry "$size" -noreset > "$tmp/xwayland.log" 2>&1 &
    pids=($! "${pids[@]}")
    for _ in $(seq 1 40); do [ -S "/tmp/.X11-unix/X$n" ] && break; sleep 0.25; done
    if gnome-shell --help 2>&1 | grep -q -- '--x11'; then
        # its bus address is left in $tmp for wm.sh to ask this window manager
        echo mutter > "$tmp/wm.kind"
        env -u WAYLAND_DISPLAY DISPLAY="$display" XDG_SESSION_TYPE=x11 dbus-run-session -- sh -c 'echo "$DBUS_SESSION_BUS_ADDRESS" > "$1"; exec gnome-shell --x11 --unsafe-mode' sh "$tmp/wm.bus" > "$tmp/wm.log" 2>&1 &
    elif command -v openbox >/dev/null; then
        # GNOME 50 dropped gnome-shell --x11: openbox, which wm.sh drives through EWMH
        echo openbox > "$tmp/wm.kind"
        env -u WAYLAND_DISPLAY DISPLAY="$display" XDG_SESSION_TYPE=x11 openbox --sm-disable > "$tmp/wm.log" 2>&1 &
    else
        echo "headless.sh: no X11 window manager (gnome-shell --x11 is gone from GNOME 50: apt install openbox)" >&2
        exit 2
    fi
    pids=($! "${pids[@]}")
    ready=0
    for _ in $(seq 1 60); do
        if DISPLAY="$display" timeout 2 xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 'window id'; then ready=1; break; fi
        sleep 0.25
    done
    [ $ready = 1 ] || { echo "headless.sh: no window manager on $display" >&2; tail -20 "$tmp/wm.log" >&2; exit 2; }
    sleep 3
fi
env WAYLAND_DISPLAY="$name" DISPLAY="$display" "$@"
