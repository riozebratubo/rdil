#!/usr/bin/env bash
# The Mac host's checks (R12), all in-process: this terminal may post no events to the window
# server (no Accessibility permission), so input is synthesized NSEvents handed to rdil's
# view, as DIL's dil/test/macos does.
#
#   1. macprobe: ⌘J as Ctrl+J, ⌘[ as Back, Esc, the mouse in backing pixels, ⌃-click as the
#      right button, a trackpad's precise scroll, the input method's preedit and commit, the
#      Edit menu on a field and the pasteboard, the system's look, the menus; VoiceOver's
#      tree read and pressed (NSAccessibility).
#   2. The pictures against DIL's (tools/macos/compare-shots.sh): blank, multiwin, openprobe,
#      multiwin's popups and Window after clicks, menuprobe's MenuBar through --menu.
#
#   cargo build -p macprobe --features accessibility -p menuprobe -p blank -p multiwin -p openprobe
#   tools/macos/host-test.sh      (ACCESSIBILITY=0: a macprobe built without the feature)
#   (DIL's builds: tools/macos/build-macos.sh --project samples/<app> --arch x86_64 --no-zip,
#   and --project tools/macos/menuprobe; --no-dil skips part 2)
set -uo pipefail
cd "$(dirname "$0")/../.."
failed=0
pass() { echo "  ok   $1"; }
fail() { echo "  FAIL $1"; failed=1; }

echo "== macprobe"
log="$HOME/Library/Logs/org.dil.macprobe/org.dil.macprobe.log"
rm -f "$log"
perl -e 'alarm shift; exec @ARGV' 90 target/debug/macprobe >/dev/null 2>&1 || fail "macprobe ran to its end (exit $?)"
expect() {
    if grep -aqF -- "$1" "$log"; then pass "$2"; else fail "$2 (no \"$1\")"; fi
}
expect "probe: ctrl+j 1" "⌘J is Ctrl+J"
expect "probe: key 16777313 mods 0" "⌘[ is Back"
expect "probe: key 16777216 mods 0" "Esc"
expect "probe: press 13,25 button 1" "a click at 10,20 pt is 13,25 dp, the left button"
expect "probe: press 38,50 button 2" "⌃-click is the right button"
expect "probe: wheel 2" "80 pt of precise scroll is 2 notches"
expect "I/probe: marked true" "the preedit is marked text"
expect "probe: text=日本" "the commit replaces the preedit"
expect "I/probe: marked after commit false" "no marked text after the commit"
expect "probe: text=日本é" "an accent-hold commit"
expect "I/probe: selected range 3,0" "the selected range in UTF-16"
expect "I/probe: menu Edit/Select All true" "Edit > Select All on the field"
expect "I/probe: menu Edit/Copy true" "Edit > Copy on the field"
expect "I/probe: pasteboard is the field's true" "the pasteboard has the field's text"
expect "I/probe: accent alpha ff" "the accent colour is read"
expect "I/probe: menus MacProbe,Edit,Window" "the standard menus"
expect "I/probe: fonts cjk true symbol true monospace true unknown refused true" "CoreText: CJK and ⌘ fall back, monospace resolves, an unknown family is refused"
expect "I/probe: done" "the script ran to its end"
if [ "${ACCESSIBILITY:-1}" = 1 ]; then
    expect "button true checkbox true field true" "VoiceOver reads a button, a check box and a text field"
    expect "I/probe: ax press true" "VoiceOver's press is taken"
    expect "probe: pressed" "...and presses the button"
    expect "I/probe: ax checkbox value 0" "a check box's value"
fi

if [ "${1:-}" != --no-dil ]; then
    echo "== the pictures against DIL's"
    shot() {
        local what="$1"; shift
        if tools/macos/compare-shots.sh "$@" >/dev/null; then pass "$what"; else fail "$what"; tools/macos/compare-shots.sh "$@" | sed 's/^/       /'; fi
    }
    shot "blank" blank -- --size 800x600
    shot "multiwin" multiwin:MultiWin -- --size 800x600
    shot "openprobe" openprobe:OpenProbe -- --size 800x600
    shot "multiwin: the bottom combo box's list" multiwin:MultiWin -- --size 800x600 --click 400,480 --shot-frames 90
    shot "multiwin: the menu" multiwin:MultiWin -- --size 800x600 --click 765,180 --shot-frames 90
    shot "multiwin: the tool window" multiwin:MultiWin -- --size 800x600 --click 63,69 --shot-frames 90
    shot "multiwin: the popup" multiwin:MultiWin -- --size 800x600 --click 448,69 --shot-frames 90
    shot "multiwin: the tooltip button" multiwin:MultiWin -- --size 800x600 --click 48,180 --shot-frames 90
    shot "menuprobe" menuprobe:MenuProbe -- --size 600x400
    shot "menuprobe: File/Open, View/Wrap lines" menuprobe:MenuProbe -- --size 600x400 --menu File/Open --menu "View/Wrap lines"
    shot "menuprobe: a disabled item is refused" menuprobe:MenuProbe -- --size 600x400 --menu File/Disabled
fi
[ $failed = 0 ] && echo "all passed" || echo "FAILED"
exit $failed
