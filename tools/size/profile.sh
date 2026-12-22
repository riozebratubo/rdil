#!/usr/bin/env bash
# The Mac's profile build (profile.ps1's sibling): an app as it ships (build-macos.sh's flags)
# but unstripped, with ld64's deduplication off so every byte stays in the function it came
# from; copied to target/size-profiles/<app>[-<name>].macho for macho.py.
#
#   tools/size/profile.sh <sample> [name] [--arch x86_64|aarch64] [--features a,b] [--lines]
#
# --lines: line tables too (the same code) and a .dSYM beside the copy, for macho.py lines.
#   python3 -I tools/size/macho.py target/size-profiles/blank-mine.macho crates
set -euo pipefail
rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
sample="${1:?sample}"
shift
name="" arch=x86_64 features="rdil/metal" lines=0
while [ $# -gt 0 ]; do
    case "$1" in
        --arch) arch="$2"; shift 2 ;;
        --features) features="$2"; shift 2 ;;
        --lines) lines=1; shift ;;
        *) name="$1"; shift ;;
    esac
done
export PATH="$HOME/.cargo/bin:$PATH" MACOSX_DEPLOYMENT_TARGET=12.0
pkg="$(sed -nE 's/^[[:space:]]*name[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' "$rust/samples/$sample/Cargo.toml" | head -1)"
triple="$arch-apple-darwin"
cd "$rust"
CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_DEBUG=$([ $lines = 1 ] && echo line-tables-only || echo false) RUSTFLAGS="-Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none -Zfmt-debug=none -Clink-arg=-Wl,-no_deduplicate ${RDIL_RUSTFLAGS:-}" \
    cargo build -q -p "$pkg" --target "$triple" --release -Zbuild-std=std,panic_abort -Zbuild-std-features=optimize_for_size \
    ${features:+--features "$features"} --target-dir "$rust/target/size"
mkdir -p "$rust/target/size-profiles"
out="$rust/target/size-profiles/$pkg${name:+-$name}.macho"
cp "$rust/target/size/$triple/release/$pkg" "$out"
if [ $lines = 1 ]; then rm -rf "$out.dSYM"; dsymutil "$out" -o "$out.dSYM"; fi
echo "$out"
