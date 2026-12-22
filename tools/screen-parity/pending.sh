#!/bin/sh
# The screens under screens/ that screens.txt does not list yet: each through rdilc, saying
# what stops it (a .dil error, or what rdilc does not emit yet). `pending.sh add` also adds
# the ones that emit to screens.txt. Run from anywhere; needs target/release/rdilc.exe.
cd "$(dirname "$0")/../.." || exit 1
mkdir -p target/emit-probe
for f in tools/screen-parity/screens/*.dil; do
    # (a C++ twin of a screen with native bodies is dilc's, not a screen: gen.py)
    case "$f" in *.cxx.dil) continue ;; esac
    s=$(basename "$f" .dil)
    lexing=--native-cxx
    [ -f "${f%.dil}.cxx.dil" ] && lexing=
    grep -q "screens/$s.dil" tools/screen-parity/screens.txt && continue
    out=$(target/release/rdilc.exe --emit-rust target/emit-probe/pending.rs $lexing "$f" 2>&1 | tr -d '\000' | head -4 | cut -c1-300)
    if [ -n "$out" ]; then
        echo "== $s: $out"
    else
        echo "== $s: emits"
        [ "$1" = add ] && echo "rdil/tools/screen-parity/screens/$s.dil" >> tools/screen-parity/screens.txt
    fi
done
