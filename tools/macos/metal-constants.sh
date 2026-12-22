#!/bin/bash
# The Metal numbers rdil-sys writes by hand (crates/rdil-sys/src/metal.rs, D23) against the
# SDK's headers: metal-constants.m prints them, this compares (R12).
#
#   tools/macos/metal-constants.sh
set -u
here="$(cd "$(dirname "$0")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
clang -framework Metal -framework Foundation "$here/tools/macos/metal-constants.m" -o "$work/c" || exit 2
fail=0 n=0
while read -r name want; do
    n=$((n + 1))
    expr="$(sed -nE "s/^const $name: [a-z0-9]+ = (.*);/\1/p" "$here/crates/rdil-sys/src/metal.rs")"
    # the right-hand sides are numbers or (a << b) + c
    got="$(python3 -I -c "print(int(eval('''$expr''', {'__builtins__': {}})))" 2>/dev/null)"
    if [ "$got" != "$want" ]; then
        echo "  $name: rdil $expr ($got), the SDK $want"
        fail=1
    fi
done < <("$work/c")
[ $fail = 0 ] && echo "$n constants: all as the SDK has them" || echo "differences above"
exit $fail
