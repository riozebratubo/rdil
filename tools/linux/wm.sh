#!/usr/bin/env bash
# What the headless compositor itself knows of its windows (inside headless.sh only), a
# line per window:  title|x y width height|type|transient-for|monitor|focused
# type is mutter's MetaWindowType: 0 normal, 3 dialog, 4 modal dialog.
#
#   tools/linux/wm.sh                 list the windows
#   tools/linux/wm.sh resize T W H    ask for a size, as a keyboard resize would
#   tools/linux/wm.sh move T X Y      put its frame there
#   tools/linux/wm.sh maximize T      maximise it, as Super+Up would (which a headless GNOME
#   tools/linux/wm.sh unmaximize T    50 does not take from injected keys)
set -eu
[ -n "${RDIL_HEADLESS_TMP:-}" ] || { echo "wm.sh: only inside headless.sh (never the real desktop)" >&2; exit 2; }
# under --x11 with openbox (GNOME 50 has no gnome-shell --x11): EWMH, the same lines
if [ "$(cat "$RDIL_HEADLESS_TMP/wm.kind" 2>/dev/null)" = openbox ]; then
    exec python3 -I "$(dirname "$0")/x11wm.py" "$@"
fi
# under --x11 the windows are the inner window manager's, on its own bus
[ ! -s "$RDIL_HEADLESS_TMP/wm.bus" ] || export DBUS_SESSION_BUS_ADDRESS="$(cat "$RDIL_HEADLESS_TMP/wm.bus")"
eval_js() {
    gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval "$1"
}
all='global.get_window_actors().map(a => a.meta_window)'
if [ "${1:-}" = resize ]; then
    eval_js "$all.filter(w => w.get_title() === '$2').forEach(w => { const r = w.get_frame_rect(); w.move_resize_frame(true, r.x, r.y, $3, $4); })" > /dev/null
elif [ "${1:-}" = maximize ] || [ "${1:-}" = unmaximize ]; then
    # mutter 49+ takes no argument; before, the directions (3: both)
    eval_js "$all.filter(w => w.get_title() === '$2').forEach(w => { try { w.$1(); } catch (e) { w.$1(3); } })" > /dev/null
elif [ "${1:-}" = move ]; then
    eval_js "$all.filter(w => w.get_title() === '$2').forEach(w => w.move_frame(true, $3, $4))" > /dev/null
else
    eval_js "$all.map(w => { const r = w.get_frame_rect(); const o = w.get_transient_for(); return [w.get_title(), [r.x, r.y, r.width, r.height].join(' '), w.get_window_type(), o ? o.get_title() : '', w.get_monitor(), w.has_focus()].join('|'); }).join('~')" |
        sed -e "s/^(true, '\"//" -e "s/\"')$//" | tr '~' '\n'
fi
