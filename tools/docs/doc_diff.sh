#!/usr/bin/env bash
# First differences of one docs example between DIL's and rdil's runner (D88), script by
# script: bash tools/docs/doc_diff.sh doc515001 [lines]
cd "$(dirname "$0")/../.."
id=$1; n=${2:-30}
W=build/doc-parity/run
for L in $(grep -n "^$id " $W/list.txt | cut -d: -f1); do
  line=$(sed -n "${L}p" $W/list.txt)
  a=$(echo "$line" | $W/cpp/Release/screen_run.exe 2>/dev/null)
  b=$(echo "$line" | target/doc-parity/release/screen_run_material.exe 2>/dev/null)
  if [ "$a" != "$b" ]; then
    echo "== $line"
    echo "$line" | SCREEN_DETAIL=1 $W/cpp/Release/screen_run.exe 2>&1 >/dev/null | sed 's/\r$//' > /tmp/dd_a.txt
    echo "$line" | SCREEN_DETAIL=1 target/doc-parity/release/screen_run_material.exe 2>&1 >/dev/null | sed 's/\r$//' > /tmp/dd_b.txt
    diff <(grep -v stamp /tmp/dd_a.txt) <(grep -v stamp /tmp/dd_b.txt) | head -$n
    exit 0
  fi
done
echo "all scripts the same when run alone"
