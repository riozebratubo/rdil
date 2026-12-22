#!/usr/bin/env bash
# Says what building and testing rdil on this Mac needs and what is missing, with how to get
# it. Changes nothing (DIL's tools/macos/bootstrap.sh). Bash 3.2.
#
#   tools/macos/bootstrap.sh
set -uo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
missing=0
ok() { printf '  ok      %-18s %s\n' "$1" "$2"; }
miss() { printf '  MISSING %-18s %s\n' "$1" "$2"; missing=$((missing + 1)); }
opt() { printf '  --      %-18s %s\n' "$1" "$2"; }

echo "to build"
if xcode-select -p >/dev/null 2>&1; then ok xcode "$(xcode-select -p)"; else miss xcode "xcode-select --install (or Xcode from the App Store)"; fi
for t in clang lipo codesign ditto plutil git; do
    if command -v $t >/dev/null 2>&1; then ok $t "$(command -v $t)"; else miss $t "Xcode's command-line tools"; fi
done
if command -v rustup >/dev/null 2>&1; then
    channel="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$rust/rust-toolchain.toml")"
    if rustup toolchain list | grep -q "^$channel"; then
        ok toolchain "$channel"
        for t in x86_64-apple-darwin aarch64-apple-darwin; do
            if rustup target list --installed --toolchain "$channel" | grep -q "^$t"; then ok "$t" "installed"; else miss "$t" "rustup target add $t --toolchain $channel"; fi
        done
        if rustup component list --installed --toolchain "$channel" | grep -q '^rust-src'; then ok rust-src "installed (release builds rebuild std)"; else miss rust-src "rustup component add rust-src --toolchain $channel"; fi
    else
        miss toolchain "$channel: rustup toolchain install $channel (D73: at user level)"
    fi
else
    miss rustup "https://rustup.rs, at user level (~/.cargo, ~/.rustup; D73)"
fi
command -v python3 >/dev/null 2>&1 && ok python3 "$(command -v python3)" || miss python3 "the scripts' helpers"

echo "to test"
if xcrun -sdk macosx metal --version >/dev/null 2>&1; then
    ok "metal compiler" "$(xcrun -sdk macosx metal --version 2>/dev/null | head -1)"
else
    opt "metal compiler" "not installed: tools/macos/msl-cases.sh skips validation (xcodebuild -downloadComponent MetalToolchain)"
fi
dil="${DIL_ROOT:-$rust/../dil}/build/dilc/bin/dilc"
[ -x "$dil" ] && ok "DIL's dilc" "$dil (msl-cases compares with it)" || opt "DIL's dilc" "not built: msl-cases.sh only compiles"
[ -d "$rust/../dil/out/blank-macos" ] && ok "DIL's samples" "../dil/out/*-macos (compare-shots, host-test)" || opt "DIL's samples" "../dil/tools/macos/build-macos.sh --project samples/blank --arch x86_64 --no-zip (and multiwin, openprobe, tools/macos/menuprobe)"

echo
[ $missing = 0 ] && echo "nothing missing" || echo "$missing missing"
exit $missing
