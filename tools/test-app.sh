#!/usr/bin/env bash
# Builds and runs an app's tests (DIR/tests, a crate of its own beside the app), wherever the app's
# folder is. The sibling of tools/test-app.ps1.
#
#   tools/test-app.sh DIR [--rdil-root DIR] [cargo test's arguments, such as --test NAME or -- -silent]
#
# The test crate names rdil's crates by version (rdil-test = "1"), as an app does; this hands cargo the
# config that patches them to an rdil tree, as build.sh does for the app (RDIL_VERSIONS.md). The checkout
# is --rdil-root, RDIL_ROOT, the rdil-root.txt at or above the app, else this one; its working tree is
# what the tests build against, and its target/ is shared.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
die() { echo "test-app.sh: $*" >&2; exit 1; }
case "${1:-}" in
    '' | -h | --help) sed -n '2,/^set -e/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
esac
app="$1"; shift
root_arg=''
case "${1:-}" in
    --rdil-root) root_arg="$2"; shift 2 ;;
    --rdil-root=*) root_arg="${1#--rdil-root=}"; shift ;;
esac
. "$here/tools/rdil-root.sh"
found="$(resolve_rdil_root "$root_arg" "$app" "$here")" || exit 1
if [ "$found" != "$here" ]; then
    echo "rdil        $found (its tools/test-app.sh does this)"
    RDIL_ROOT="$found" exec "$found/tools/test-app.sh" "$app" "$@"
fi
dir="$(cd "$app" 2>/dev/null && pwd)" || die "no folder $app"
[ ! -f "$dir/tests/Cargo.toml" ] || dir="$dir/tests"
[ -f "$dir/Cargo.toml" ] || die "no tests/Cargo.toml or Cargo.toml in $dir"
cd "$here"   # the tree's toolchain
said="$(unset RUSTFLAGS CARGO_TARGET_DIR RUSTUP_TOOLCHAIN && cargo run -q -p rdil-install -- use "$dir" --local)" \
    || die "rdil-install use $dir failed"
config='' target=''
while IFS='=' read -r k v; do
    case "$k" in config) config="$v" ;; target) target="$v" ;; esac
done <<< "$said"
exec cargo test --manifest-path "$dir/Cargo.toml" ${config:+--config "$config"} --target-dir "$target" "$@"
