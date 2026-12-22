#!/bin/sh
# Every file of the controls library through rdilc, as itself (what an app's build does
# with each): how many emit, and what the others wait on.
#   sh tools/controls-dev/files.sh [controls-dir] [style] [extra rdilc switches...]
# controls-dir defaults to from-dil/dil/controls with --native-cxx (DIL's own, C++ bodies);
# give `controls` for controls (Rust bodies). Writes
# target/emit-probe/control-files-<style>.txt, one line a refusal: "<file>\t<what>".
# Needs target/release/rdilc.exe.
cd "$(dirname "$0")/../.." || exit 1
dir=${1:-from-dil/dil/controls}
style=${2:-material}
[ $# -ge 2 ] && shift 2 || shift $#
native=--native-cxx
[ "$dir" = "controls" ] && native=
mkdir -p target/emit-probe/control-files
out=target/emit-probe/control-files-$style.txt
: > "$out"
n=0
ok=0
for f in "$dir"/common/*.dil "$dir/$style"/*.dil "$dir"/nav/*.dil "$dir"/audio/*.dil "$dir"/inbound/*.dil "$dir"/tray/*.dil; do
    [ -f "$f" ] || continue
    name=$(basename "$f" .dil)
    # (a style's own file takes the place of the shared one of the same name)
    case "$f" in */common/*) [ -f "$dir/$style/$name.dil" ] && continue ;; esac
    n=$((n + 1))
    mods=""
    case "$f" in
        */nav/*) mods="--module nav" ;;
        */audio/*) mods="--module audio" ;;
        */inbound/*) mods="--module inbound" ;;
        */tray/*) mods="--module tray" ;;
    esac
    said=$(target/release/rdilc.exe --emit-rust target/emit-probe/control-files/$name.rs $native "$f" --controls "$dir" --style "$style" $mods "$@" 2>&1 | tr -d '\000\r')
    if echo "$said" | grep -q "not emitted yet"; then
        echo "$said" | grep -o "rdilc: .*" | sed 's/rdilc: //; s/ is not emitted yet//g' | tr ';' '\n' | sed "s/^ *//; s|^|$name\t|" >> "$out"
    elif [ -n "$said" ]; then
        echo "$said" | head -2 | cut -c1-220 | sed "s|^|$name\tERROR: |" >> "$out"
    else
        ok=$((ok + 1))
    fi
done
echo "$ok of $n emit; the rest in $out"
cut -f2 "$out" | sed 's/ ([^)]*)//; s/`[^`]*`/X/g' | sort | uniq -c | sort -rn | head -40
