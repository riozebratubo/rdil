#!/usr/bin/env bash
# rdil's Mac pictures against DIL's (R12): the same app, the same switches, both shot, each
# window's picture compared byte for byte (the main one, and <shot>.w<n>.bmp for the
# windows of Window elements and popups).
#
#   tools/macos/compare-shots.sh [--dil DIR] [--rdil DIR] [--out DIR] SAMPLE[:Name] [-- app switches...]
#
#   --dil DIR   where DIL's builds are (default: ../out, tools/macos/build-macos.sh's)
#   --rdil DIR  where rdil's binaries are (default: target/debug)
#   --out DIR   where the pictures go (default: a folder under $TMPDIR)
#
# Example: tools/macos/compare-shots.sh multiwin:MultiWin -- --size 800x600 --click 400,480
# Exit 0 when every picture is identical. A window only one side drew is a difference.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
dil_dir="$here/../out" rdil_dir="$here/target/debug" out=""
while [ $# -gt 0 ]; do
    case "$1" in
        --dil) dil_dir="$2"; shift 2 ;;
        --rdil) rdil_dir="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        *) break ;;
    esac
done
[ $# -ge 1 ] || { echo "usage: compare-shots.sh [--dil DIR] [--rdil DIR] [--out DIR] SAMPLE[:Name] [-- switches]" >&2; exit 2; }
sample="${1%%:*}"
name="${1#*:}"
[ "$name" != "$1" ] || name="$(echo "${sample:0:1}" | tr a-z A-Z)${sample:1}"
shift
[ "${1:-}" != "--" ] || shift
out="${out:-${TMPDIR:-/tmp}/rdil-shots}"
mkdir -p "$out"
rm -f "$out/dil-$sample".bmp* "$out/rdil-$sample".bmp*

# a run that hangs is ended (macOS has no timeout(1))
run() { perl -e 'alarm shift; exec @ARGV' 60 "$@" >/dev/null 2>&1; }

dil_exe="$dil_dir/$sample-macos/$name.app/Contents/MacOS/$name"
[ -x "$dil_exe" ] || { echo "no DIL build at $dil_exe (tools/macos/build-macos.sh --project samples/$sample)" >&2; exit 2; }
[ -x "$rdil_dir/$sample" ] || { echo "no rdil build at $rdil_dir/$sample" >&2; exit 2; }
run "$dil_exe" "$@" --shot "$out/dil-$sample.bmp"
run "$rdil_dir/$sample" "$@" --shot "$out/rdil-$sample.bmp"

fail=0
for d in "$out/dil-$sample".bmp*; do
    leaf="${d##*/dil-}"
    r="$out/rdil-$leaf"
    if [ ! -f "$r" ]; then echo "  $leaf: DIL only"; fail=1; continue; fi
    if cmp -s "$d" "$r"; then echo "  $leaf: identical"; else echo "  $leaf: DIFFERS"; fail=1; fi
done
for r in "$out/rdil-$sample".bmp*; do
    leaf="${r##*/rdil-}"
    [ -f "$out/dil-$leaf" ] || { echo "  $leaf: rdil only"; fail=1; }
done
[ -f "$out/dil-$sample.bmp" ] || { echo "  DIL wrote no picture"; fail=1; }
exit $fail
