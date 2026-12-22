#!/bin/sh
# Every ok_ case of DIL's tests through rdilc: how many emit, and what the others wait on.
# Writes target/emit-probe/refusals.txt, one line per refusal: "<case>\t<what is not emitted>"
# (sorted by case), for whoever cannot run rdilc to read. Needs target/release/rdilc.exe.
cd "$(dirname "$0")/../.." || exit 1
mkdir -p target/emit-probe
out=target/emit-probe/refusals.txt
: > "$out"
n=0
ok=0
for f in ../dil/tests/*/cases/ok_*.dil; do
    n=$((n + 1))
    said=$(target/release/rdilc.exe --emit-rust target/emit-probe/survey.rs --native-cxx "$f" 2>&1 | tr -d '\000')
    if echo "$said" | grep -q "not emitted yet"; then
        echo "$said" | grep -o "rdilc: .*" | sed 's/rdilc: //; s/ is not emitted yet//g' | tr ';' '\n' | sed "s/^ *//; s|^|$(basename "$f" .dil)\t|" >> "$out"
    elif [ -n "$said" ]; then
        echo "$said" | head -2 | sed "s|^|$(basename "$f" .dil)\tERROR: |" >> "$out"
    else
        ok=$((ok + 1))
    fi
done
echo "$ok of $n emit; the rest in $out"
cut -f2 "$out" | sed 's/ ([^)]*)//; s/`[^`]*`/X/g' | sort | uniq -c | sort -rn | head -${1:-25}
