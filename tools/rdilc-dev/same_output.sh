#!/usr/bin/env bash
# Whether rdilc still writes the same Rust for a set of screens as the copies kept in
# target/emit-probe/before (made with: rdilc --emit-rust target/emit-probe/before/<s>.rs
# --native-cxx tools/screen-parity/screens/<s>.dil). For checking that a change to the
# emitter that should not touch existing output did not.
#
#     tools/rdilc-dev/same_output.sh blocks1 blocks2 ...      (from the repository)
set -u
mkdir -p target/emit-probe/after
bad=0
for s in "$@"; do
    target/release/rdilc.exe --emit-rust "target/emit-probe/after/$s.rs" --native-cxx "tools/screen-parity/screens/$s.dil" >/dev/null 2>&1
    if cmp -s "target/emit-probe/before/$s.rs" "target/emit-probe/after/$s.rs"; then
        echo "same    $s"
    else
        echo "DIFFERS $s"
        diff "target/emit-probe/before/$s.rs" "target/emit-probe/after/$s.rs" | head -8
        bad=1
    fi
done
exit $bad
