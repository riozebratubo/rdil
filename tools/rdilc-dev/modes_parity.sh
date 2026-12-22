#!/bin/sh
# rdilc's --compile-catalog and --compile-icons beside dilc's, on DIL's own test inputs: the
# exit code and what each says (stdout + stderr) must be the same; the files they write are
# C++ and Rust, so those are only counted (strings in a catalog, icons in a set).
# Run from anywhere; needs DIL's build/dilc/bin/dilc.exe and this tree's target/release/rdilc.exe.
rdil="$(cd "$(dirname "$0")/../.." && pwd)"
cd "${DIL_ROOT:-$rdil/../dil}" || exit 1   # DIL's checkout: its test inputs and its dilc
dilc=build/dilc/bin/dilc.exe
rdilc="$rdil/target/release/rdilc.exe"
out="$rdil/target/emit-probe/modes"
rm -rf "$out"
mkdir -p "$out"
bad=0
one() { # mode, input
    name=$(basename "$2")
    "$dilc" "$1" "$2" -o "$out/c_$name" > "$out/c_$name.txt" 2>&1
    ec=$?
    "$rdilc" "$1" "$2" -o "$out/r_$name" > "$out/r_$name.txt" 2>&1
    er=$?
    # (each names itself in its messages)
    sed 's/^rdilc:/dilc:/' "$out/r_$name.txt" | tr -d '\r' > "$out/r_$name.norm"
    tr -d '\r' < "$out/c_$name.txt" > "$out/c_$name.norm"
    if [ "$ec" != "$er" ] || ! cmp -s "$out/c_$name.norm" "$out/r_$name.norm"; then
        bad=$((bad + 1))
        echo "DIFFERS $1 $2: exit $ec vs $er"
        diff "$out/c_$name.norm" "$out/r_$name.norm" | head -8
    else
        echo "same    $1 $2 (exit $ec; dilc wrote $(find "$out/c_$name" -type f 2>/dev/null | wc -l) file(s), rdilc $(find "$out/r_$name" -type f 2>/dev/null | wc -l))"
    fi
}
one --compile-catalog tests/runtime-platform/fr.po
for f in tests/regress/compiler-1019/tooling/cases/cat_*.po; do one --compile-catalog "$f"; done
one --compile-icons "$rdil/from-dil/tests/app-data/d2/icons/manifest.txt"
echo "$bad differ"
