#!/usr/bin/env bash
# The desktop's services through the portals, from the window probe (tools/linux/winprobe):
# the Save and folder dialogs, keep-awake (Inhibit) and opening a URL (OpenURI). Wayland
# only: the portals' dialogs open on the shell, not on the X11 session's window manager.
#
#   cargo build -p winprobe && tools/linux/portal-test.sh
set -uo pipefail
cd "$(dirname "$0")/../.."
if [ "${1:-}" != --inside ]; then
    [ -x target/debug/winprobe ] || { echo "portal-test.sh: build winprobe first" >&2; exit 2; }
    out="$(mktemp -d)"
    trap 'rm -rf "$out"' EXIT
    timeout 240 tools/linux/headless.sh -- "$0" --inside "$out" 2>"$out/bus.log" || {
        grep -v dbus-daemon "$out/bus.log" | tail -5
        exit 1
    }
    exit 0
fi

out="$2"
x=(python3 -I tools/linux/input.py --wayland)
# A handler for the probe's own URL scheme, in the private session's folders. Never
# outside headless.sh: this writes the user's data and config folders.
[ -n "${RDIL_HEADLESS_TMP:-}" ] && [ "${XDG_DATA_HOME#"$RDIL_HEADLESS_TMP"}" != "$XDG_DATA_HOME" ] || exit 2
mkdir -p "$XDG_DATA_HOME/applications" "$XDG_CONFIG_HOME"
printf '#!/bin/sh\nprintf "%%s\\n" "$1" >> "%s/opened"\n' "$out" > "$out/handler"
chmod +x "$out/handler"
cat > "$XDG_DATA_HOME/applications/rdil-test.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=rdil test handler
Exec=$out/handler %u
MimeType=x-scheme-handler/rdiltest;
EOF
printf '[Default Applications]\nx-scheme-handler/rdiltest=rdil-test.desktop\n' > "$XDG_CONFIG_HOME/mimeapps.list"
update-desktop-database "$XDG_DATA_HOME/applications"
sleep 2 # the services already running watch the folders
echo "     handler: $(gio mime x-scheme-handler/rdiltest 2>&1 | head -1)"

dbus-monitor --session "destination='org.freedesktop.portal.Desktop'" > "$out/bus-calls" 2>/dev/null &
m=$!
target/debug/winprobe --backend wayland > "$out/app.log" 2>&1 &
p=$!
trap 'kill $p $m 2>/dev/null' EXIT
sleep 4

failures=0
seen=0 seen_bus=0
mark() { seen=$(wc -l < "$out/app.log"); seen_bus=$(wc -l < "$out/bus-calls"); }
result() { # name, status
    if [ "$2" = 0 ]; then
        echo "ok   $1"
    else
        echo "FAIL $1: $(grep probe: "$out/app.log" | tail -3 | tr '\n' ' ')"
        failures=$((failures + 1))
        tools/linux/screen.sh "$out/fail$failures.png" > /dev/null 2>&1
    fi
}
expect() { tail -n "+$((seen + 1))" "$out/app.log" | grep -qF -- "$2"; result "$1" $?; }
asked() { tail -n "+$((seen_bus + 1))" "$out/bus-calls" | grep -qF -- "$2"; result "$1" $?; }

tools/linux/wm.sh move WinProbe 300 150
sleep 1
read -r -a r <<< "$(tools/linux/wm.sh | awk -F'|' '$1 == "WinProbe" { print $2 }')"
# the right column's buttons: 0.8 px a dp
button() { "${x[@]}" click $((r[0] + 240)) $((r[1] + r[3] - 400 + $1)) sleep "$2"; }

mark
button 32 5
"${x[@]}" key Control_L+a type "$out/saved.txt" sleep 0.5 key Return sleep 3
# GNOME 50's chooser (Nautilus's) takes no path in its name field: the name, then the folder
# in its location bar, then its Save button (bottom right). Never only the name: the dialog
# starts in the real home.
read -r -a d <<< "$(tools/linux/wm.sh | awk -F'|' '$1 == "Save" { print $2 }')"
if [ ${#d[@]} = 4 ]; then
    "${x[@]}" key Control_L+a type saved.txt sleep 0.3 key Control_L+l sleep 0.5 type "$out/" sleep 0.3 key Return sleep 1.5
    "${x[@]}" click $((d[0] + d[2] - 61)) $((d[1] + d[3] - 34)) sleep 3
fi
expect "a name chosen in the portal's Save dialog" "probe: save as $out/saved.txt"
mark
button 32 5
"${x[@]}" key Escape sleep 3
expect "the Save dialog cancelled" "probe: save rejected"

mkdir -p "$out/picked"
mark
button 72 5
"${x[@]}" key Control_L+l sleep 0.5 type "$out/picked/" sleep 0.5 key Return sleep 3
grep -q "probe: folder " "$out/app.log" || { "${x[@]}" key Return sleep 3; }
expect "a folder chosen in the portal's folder dialog" "probe: folder $out/picked"
mark
button 72 5
"${x[@]}" key Escape sleep 3
expect "the folder dialog cancelled" "probe: folder rejected"

mark
button 192 6
asked "a URL goes to the OpenURI portal" "interface=org.freedesktop.portal.OpenURI; member=OpenURI"
expect "and the app is told it went" "probe: opened true"
tools/linux/screen.sh "$out/link.png" > /dev/null 2>&1
grep -qxF "rdiltest:hello" "$out/opened" 2>/dev/null
result "and the handler was given it" $?

kill "$p" 2>/dev/null
wait "$p"
rc=$?
[ $rc = 0 ] && echo "ok   the app ends cleanly" || { echo "FAIL the app ended with $rc"; failures=$((failures + 1)); }

# keep-awake, against a stand-in portal (the private session cannot back the real one)
python3 -I tools/linux/fake-inhibit.py 60 > "$out/portal.log" 2>&1 &
m2=$!
sleep 2
target/debug/winprobe --backend wayland > "$out/app.log" 2>&1 &
p=$!
trap 'kill $p $m $m2 2>/dev/null' EXIT
sleep 4
tools/linux/wm.sh move WinProbe 300 150
sleep 1
read -r -a r <<< "$(tools/linux/wm.sh | awk -F'|' '$1 == "WinProbe" { print $2 }')"
# The only keyboard here is input.py's, and it goes when input.py ends: the window then
# loses the focus, and an inactive app lets go. So look while input.py is still there,
# at the last thing the portal heard.
button 112 8 &
sleep 5
[ "$(tail -1 "$out/portal.log")" = "portal: inhibit flags=12" ]
result "keep-awake holds suspend and idle off" $?
wait $!
sleep 1
[ "$(tail -1 "$out/portal.log")" = "portal: closed" ]
result "an app that is no longer in front lets go" $?
button 112 8 &
sleep 5
held="$(grep -c inhibit "$out/portal.log")"
[ "$(tail -1 "$out/portal.log")" = "portal: inhibit flags=12" ]
result "and takes it again when it is back" $?
wait $!
button 152 8 &
sleep 5
[ "$(tail -1 "$out/portal.log")" = "portal: closed" ] && [ "$(grep -c inhibit "$out/portal.log")" -le $((held + 1)) ]
result "and letting go by the app closes the request" $?
wait $!
kill "$p" "$m2" 2>/dev/null
wait "$p"
[ -n "${RDIL_KEEP:-}" ] && cp "$out/app.log" "$out/bus-calls" "$out"/*.png "$RDIL_KEEP"/ 2>/dev/null
[ $failures = 0 ]
