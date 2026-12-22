#!/bin/sh
# The census's probes (tools/rdilc-dev/probes/*.dil), each through dilc and rdilc: does dilc
# take it, and does rdilc emit it. Writes target/emit-probe/probes.txt, one line a probe:
#   <probe>\t<dilc: ok | its first error>\t<rdilc: emits | its first refusal or error>
# and prints the ones that matter -- dilc accepts and rdilc does not emit -- which are what
# R7 still owes. A probe dilc refuses says the refusal it aimed at is not reachable that way.
cd "$(dirname "$0")/../.." || exit 1
mkdir -p target/emit-probe/probe-cpp
out=target/emit-probe/probes.txt
: > "$out"
owed=0
n=0
for f in tools/rdilc-dev/probes/*.dil; do
    [ -f "$f" ] || continue
    n=$((n + 1))
    p=$(basename "$f" .dil)
    d=$(../build/dilc/bin/dilc.exe "$f" -o target/emit-probe/probe-cpp --namespace ui_probe 2>&1 | tr -d '\000\r' | grep -m1 "error" | sed 's/^[^:]*:\([0-9]*:[0-9]*\): /\1 /' | cut -c1-160)
    r=$(target/release/rdilc.exe --emit-rust target/emit-probe/probe.rs --native-cxx "$f" 2>&1 | tr -d '\000\r' | grep -m1 "error\|not emitted yet" | sed 's/^[^:]*:\([0-9]*:[0-9]*\): /\1 /; s/^[^:]*: rdilc: //' | cut -c1-160)
    printf '%s\tdilc: %s\trdilc: %s\n' "$p" "${d:-ok}" "${r:-emits}" >> "$out"
    if [ -z "$d" ] && [ -n "$r" ]; then
        owed=$((owed + 1))
        echo "OWED  $p: $r"
    fi
done
echo "$n probes: $owed owed (dilc takes it, rdilc does not emit); $(grep -c 'dilc: ok.rdilc: emits' "$out") emit already; $(grep -vc 'dilc: ok' "$out") dilc refuses; all in $out"
