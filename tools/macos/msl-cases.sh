#!/bin/bash
# rdilc's MSL, compiled by Apple's compiler (R12; DIL's tools/macos/msl-cases.sh): the same cases DIL's runs (from-dil/tools/linux/spirv-cases/*.dil and
# from-dil/tools/macos/msl-cases/*.dil, each saying on its first line what must happen), the
# shaders the controls and DIL's samples ship, and rdil's built-in shaders
# (rdil_shaders::msl), each on its own and all as one library. Where DIL's dilc is built
# (../build/dilc/bin/dilc), each case's MSL is also compared with dilc's, byte for byte.
#
#     // expect: ok          rdilc writes MSL, and the compiler takes it
#     // expect: <text>      rdilc fails, and <text> is part of what it prints
#
#   tools/macos/msl-cases.sh [-q]
#
# The compiler is `xcrun -sdk macosx metal` (the Metal toolchain: xcodebuild
# -downloadComponent MetalToolchain); without it the cases run and validation is skipped.
# Bash 3.2.
set -u
here="$(cd "$(dirname "$0")/../.." && pwd)"
# DIL's cases and controls: from-dil/ (copied); DIL's dilc only when a DIL checkout sits beside
# rdil (DIL_ROOT, else ../dil), for the byte-for-byte comparison.
root="$here/from-dil"
dilroot="${DIL_ROOT:-$here/../dil}"
quiet=0
[ "${1:-}" = -q ] && quiet=1
export PATH="$HOME/.cargo/bin:$PATH"
(cd "$here" && cargo build -q -p rdilc) || { echo "rdilc did not build"; exit 2; }
rdilc="$here/target/debug/rdilc"
dilc="$dilroot/build/dilc/bin/dilc"
[ -x "$dilc" ] || dilc=""
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

val=""
printf '#include <metal_stdlib>\nusing namespace metal;\nfragment float4 f() { return float4(1.0); }\n' >"$work/probe.metal"
if xcrun -sdk macosx metal -c -std=macos-metal2.1 "$work/probe.metal" -o /dev/null >/dev/null 2>&1; then
    val=xcrun
    echo "compiler: xcrun -sdk macosx metal ($(xcrun -sdk macosx metal --version 2>/dev/null | head -1))"
else
    echo "compiler: none -- validation skipped"
fi
[ -n "$dilc" ] && echo "comparing with: $dilc"

pass=0 fail=0 validated=0 compared=0
validate() {
    [ -n "$val" ] || return 0
    validated=$((validated + 1))
    xcrun -sdk macosx metal -c -std=macos-metal2.1 "$1" -o /dev/null >"$work/val.log" 2>&1
}
note_fail() {
    fail=$((fail + 1))
    echo "$1 FAIL ($2)"
    head -8 "$work/out.log" 2>/dev/null | sed 's/^/    /'
    [ -s "$work/val.log" ] && head -12 "$work/val.log" | sed 's/^/    /'
    : >"$work/val.log"
}

compile_dil() { # <compiler> <file.dil> <msl dir>: each compiler with its own controls (rdil's have Rust natives)
    local controls="$here/controls"
    [ "$1" = "$rdilc" ] || controls="$root/dil/controls"
    (cd "$here" && "$1" --dump-load "$2" --controls "$controls" --style material --dump-sema --msl "$3") >"$work/out.log" 2>&1
}

run_one() { # <name> <expect> <file.dil>
    local name="$1" expect="$2" f="$3" out="$work/case"
    rm -rf "$out"
    mkdir -p "$out"
    : >"$work/val.log"
    compile_dil "$rdilc" "$f" "$out/msl"
    local rc=$?
    if [ "$expect" = ok ]; then
        if [ $rc -ne 0 ]; then note_fail "$name" "rdilc exit $rc"; return; fi
        local n=0 s
        for s in "$out"/msl/*.metal; do
            [ -e "$s" ] || continue
            n=$((n + 1))
            if ! validate "$s"; then note_fail "$name" "the compiler rejected $(basename "$s")"; return; fi
        done
        if [ $n -eq 0 ]; then note_fail "$name" "no MSL written"; return; fi
        if [ -n "$dilc" ]; then
            compile_dil "$dilc" "$f" "$out/dil" >/dev/null 2>&1
            if ! diff -rq "$out/msl" "$out/dil" >"$work/out.log" 2>&1; then note_fail "$name" "rdilc's MSL is not dilc's"; return; fi
            compared=$((compared + 1))
        fi
    else
        if [ $rc -eq 0 ] || ! grep -qF -- "$expect" "$work/out.log"; then
            note_fail "$name" "expected: $expect; rdilc exit $rc"
            return
        fi
    fi
    pass=$((pass + 1))
    [ $quiet = 1 ] || printf '%-40s ok\n' "$name"
}

for f in "$root"/tools/linux/spirv-cases/*.dil "$root"/tools/macos/msl-cases/*.dil; do
    [ -e "$f" ] || continue
    first="$(head -1 "$f")"
    case "$first" in
        "// expect: "*) ;;
        *) echo "$(basename "$f"): no '// expect:' line"; exit 2 ;;
    esac
    run_one "$(basename "$f")" "${first#// expect: }" "$f"
done

# the shaders that ship
for f in "$here/controls/common/checkers.dil" "$here/controls/common/saturation_lightness_picker.dil" \
         "$here/samples/effects/effects.dil" "$here/samples/demo/main_screen.dil"; do
    [ -e "$f" ] || continue
    run_one "shipped/$(basename "$f")" ok "$f"
done

# rdil's built-in shaders: the Rust string constants of rdil_shaders::msl, written back out
mkdir -p "$work/builtins"
python3 -I - "$here/crates/rdil-shaders/src/msl.rs" "$work/builtins" <<'EOF'
import re, sys
src = open(sys.argv[1], encoding="utf-8").read()
for m in re.finditer(r'pub const MSL_([A-Z0-9_]+): &str = concat!\((.*?)\n\);', src, re.S):
    parts = re.findall(r'"((?:[^"\\]|\\.)*)"', m.group(2))
    text = "".join(bytes(p, "utf-8").decode("unicode_escape").encode("latin-1").decode("utf-8") for p in parts)
    open(f"{sys.argv[2]}/{m.group(1)}.metal", "w", encoding="utf-8").write(text)
EOF
n=0
for s in "$work"/builtins/*.metal; do
    [ -e "$s" ] || continue
    n=$((n + 1))
    b="$(basename "$s" .metal)"
    if validate "$s"; then
        pass=$((pass + 1))
        [ $quiet = 1 ] || printf '%-40s ok\n' "builtin/$b"
    else
        note_fail "builtin/$b" "the compiler rejected it"
    fi
done
[ $n -gt 0 ] || note_fail "builtins" "no MSL_ constant in rdil_shaders::msl"
cat "$work"/builtins/*.metal >"$work/all.metal"
if validate "$work/all.metal"; then
    pass=$((pass + 1))
    [ $quiet = 1 ] || printf '%-40s ok\n' "builtin/(one library)"
else
    note_fail "builtin/(one library)" "the compiler rejected the concatenation"
fi

echo "$pass passed, $fail failed ($validated MSL file(s) compiled, $compared case(s) equal to dilc's)"
[ $fail -eq 0 ]
