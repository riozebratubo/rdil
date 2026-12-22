#!/usr/bin/env bash
# rdilc --subset-font against dilc's, byte for byte (D88): the same font, the same sources
# list, plain and --ligatures. Give a TrueType and a CFF font to cover both cutters.
#
#   bash tools/font-cut/compare.sh <sources.txt> <font>...
#
# From this repository's root. Needs this tree's target/debug/rdilc.exe and DIL's
# build/dilc/bin/dilc.exe, in DIL's checkout: $DIL_ROOT, else ../dil. A sources list is what a
# DIL build writes to build/<abi>-<app>/gen/fonts/sources.txt.
set -e
[ $# -ge 2 ] || { echo "usage: bash tools/font-cut/compare.sh <sources.txt> <font>..." >&2; exit 2; }
L=$1; shift
DIL=${DIL_ROOT:-../dil}
O=build/font-cut
mkdir -p "$O"
fail=0
for F in "$@"; do
    for lig in "" --ligatures; do
        "$DIL/build/dilc/bin/dilc.exe" --subset-font "$F" "$O/d.bin" "$L" $lig >/dev/null
        target/debug/rdilc.exe --subset-font "$F" "$O/r.bin" "$L" $lig >/dev/null
        if cmp -s "$O/d.bin" "$O/r.bin"; then echo "same: $F $lig"; else echo "DIFFER: $F $lig"; fail=1; fi
    done
done
exit $fail
