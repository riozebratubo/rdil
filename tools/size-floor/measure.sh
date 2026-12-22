#!/usr/bin/env bash
# R0's size floor on Linux, macOS and iOS (measure.ps1 does Windows and Android).
# Builds floor-exe plain and with build-std, prints a table to add to RESULTS.md.
#   Linux:  tools/size-floor/measure.sh            (x86_64 + aarch64 when its linker is set)
#   macOS:  tools/size-floor/measure.sh            (both darwin targets + iOS device/sim)
set -euo pipefail
cd "$(dirname "$0")"
BSTD="-Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none -Zfmt-debug=none"

case "$(uname -s)" in
  Linux)  targets="x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu" ;;
  Darwin) targets="x86_64-apple-darwin aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim" ;;
  *) echo "run measure.ps1 on Windows"; exit 1 ;;
esac

echo "| binary ($(rustc --version)) | plain | bstd |"
echo "|---|---|---|"
for t in $targets; do
  sizes=""
  for mode in plain bstd; do
    dir="target/$mode-$t"
    if [ "$mode" = plain ]; then
      RUSTFLAGS="" cargo build -q --release -p floor-exe --target "$t" --target-dir "$dir" || { sizes="$sizes | (failed)"; continue; }
    else
      RUSTFLAGS="$BSTD" cargo build -q --release -p floor-exe --target "$t" --target-dir "$dir" -Zbuild-std=std,panic_abort || { sizes="$sizes | (failed)"; continue; }
    fi
    f="$dir/$t/release/floor"
    sizes="$sizes | $(wc -c < "$f" | tr -d ' ')"
  done
  echo "| $t$sizes |"
done
