#!/usr/bin/env bash
# Screenshots of every built Mac app (DIL's tools/macos/mac-shots.sh): each its own --shot (the
# frame the app drew, read back from its renderer) at a fixed 1024x720-point window, with a fresh
# data folder (HOME) so nothing remembered changes it. Build them first
# (tools/macos/build-all.sh --mac-arch x86_64).
#
#   tools/macos/mac-shots.sh [--renderer metal|gl] [--from DIR] [--compare DIR] [app...]
#
# Pictures and logs: target/mac-shots/<renderer>/ (an app named by its out/<app>-macos folder).
# --from DIR shoots the builds in DIR instead (DIL's ../out, built with its build-all-macos.sh),
# into target/mac-shots/<renderer>-from/. --compare DIR then sets each picture beside the one of
# the same name in DIR, byte for byte, and says where two differ (tools/macos/bmpdiff.py).
# On a machine with no Metal device (a VM) both sides draw with OpenGL whatever is asked.
set -uo pipefail
rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
renderer=metal from='' compare='' apps=()
while [ $# -gt 0 ]; do
    case "$1" in
        --renderer) renderer="$2"; shift 2 ;;
        --from) from="$2"; shift 2 ;;
        --compare) compare="$2"; shift 2 ;;
        *) apps+=("$1"); shift ;;
    esac
done
builds="${from:-$rust/out}"
out="$rust/target/mac-shots/$renderer${from:+-from}"
mkdir -p "$out"
tmo() { perl -e 'alarm shift; exec @ARGV or die' "$@"; }
fail=0
for d in "$builds"/*-macos; do
    [ -d "$d" ] || continue
    app="$(basename "$d" | sed 's/-macos$//')"
    if [ ${#apps[@]} -gt 0 ]; then case " ${apps[*]} " in *" $app "*) ;; *) continue ;; esac; fi
    bundle="$(ls -d "$d"/*.app 2>/dev/null | head -1)"
    [ -n "$bundle" ] || continue
    exe="$bundle/Contents/MacOS/$(/usr/libexec/PlistBuddy -c 'Print CFBundleExecutable' "$bundle/Contents/Info.plist")"
    data="$(mktemp -d)"
    rm -f "$out/$app.bmp"
    if HOME="$data" tmo 120 "$exe" --renderer "$renderer" --size 1024x720 --shot "$out/$app.bmp" --shot-frames 12 \
         > "$out/$app.log" 2>&1 && [ -f "$out/$app.bmp" ]; then
        printf '%-20s shot  %s\n' "$app" "$(sed -n 's/.*wrote .*(\(.*\))$/\1/p' "$out/$app.log" | tail -1)"
    else
        printf '%-20s FAIL  (see %s)\n' "$app" "$out/$app.log"; fail=$((fail + 1))
    fi
    rm -rf "$data"
done
if [ -n "$compare" ]; then
    same=0 differ=0
    for a in "$out"/*.bmp; do
        [ -f "$a" ] || continue
        n="$(basename "$a")"
        b="$compare/$n"
        [ -f "$b" ] || continue
        if cmp -s "$a" "$b"; then
            same=$((same + 1))
        else
            differ=$((differ + 1))
            printf '%-20s differs: %s\n' "${n%.bmp}" "$(python3 -I "$rust/tools/macos/bmpdiff.py" "$b" "$a" 2>&1 | head -1)"
        fi
    done
    echo "identical $same, different $differ"
    [ "$differ" = 0 ] || fail=$((fail + differ))
fi
echo "shots in $out"
exit $fail
