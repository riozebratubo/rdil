#!/usr/bin/env bash
# Lets an rdil app outside this repository build with plain cargo and with an IDE's rust-analyzer, as
# build.sh builds it (RDIL_VERSIONS.md, "Which rdil checkout builds an app"). The sibling of
# tools/cargo-config.ps1.
#
#   tools/cargo-config.sh DIR [--local-rdil] [--rdil-root DIR]
#
# An app names rdil's crates by version (rdil = "1"); build.sh hands cargo a config that patches them to
# a tree on every build. This writes that config where cargo finds it by itself, DIR/.cargo/config.toml,
# and, when the app has no rust-toolchain.toml, a copy of the tree's (the nightly rdil is built with).
#
# The tree is the one build.sh would take: the rdil checkout found as --rdil-root, RDIL_ROOT, the app's
# rdil-root.txt, else this checkout -- another checkout's own cargo-config.sh does the work -- and in it
# what the app's Manifest.json "rdil" says: a version (installed now when it is not) or "local" (the
# working tree; --local-rdil forces it). Both files say where rdil is on this machine: keep them out of
# the app's git. Run this again after changing "rdil" or the checkout.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
die() { echo "cargo-config.sh: $*" >&2; exit 1; }
args_given=("$@") project='' local_rdil=0 rdil_root_arg=''
while [ $# -gt 0 ]; do
    case "$1" in
        --local-rdil) local_rdil=1; shift ;;
        --rdil-root) rdil_root_arg="$2"; shift 2 ;;
        --rdil-root=*) rdil_root_arg="${1#--rdil-root=}"; shift ;;
        --project) project="$2"; shift 2 ;;
        -h | --help) sed -n '2,/^set -e/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
        -*) die "unknown option $1 (see --help)" ;;
        *) [ -z "$project" ] || die "one app only"; project="$1"; shift ;;
    esac
done
[ -n "$project" ] || die "name the app: its folder, relative to the current folder or full (../myapp)"

. "$here/tools/rdil-root.sh"
found="$(resolve_rdil_root "$rdil_root_arg" "$project" "$here")" || exit 1
if [ "$found" != "$here" ]; then
    echo "rdil        $found (its tools/cargo-config.sh does this)"
    rest=()
    while IFS= read -r -d '' a; do rest+=("$a"); done < <(without_rdil_root ${args_given[@]+"${args_given[@]}"})
    RDIL_ROOT="$found" exec "$found/tools/cargo-config.sh" ${rest[@]+"${rest[@]}"}
fi

dir="$(cd "$project" 2>/dev/null && pwd)" || die "no folder $project"
[ -f "$dir/Cargo.toml" ] || die "no Cargo.toml in $dir"
mkdir -p "$dir/.cargo"
use_args=(use "$dir" --config-out "$dir/.cargo/config.toml")
[ "$local_rdil" = 0 ] || use_args+=(--local)
# rdil-install, run from this checkout (its own toolchain, none of the caller's settings), as build.sh runs it
said="$(cd "$here" && unset RUSTFLAGS CARGO_TARGET_DIR RUSTUP_TOOLCHAIN && cargo run -q -p rdil-install -- "${use_args[@]}")" \
    || die "rdil-install use $dir failed"
tree='' member='' version=''
while IFS='=' read -r k v; do
    case "$k" in tree) tree="$v" ;; member) member="$v" ;; version) version="$v" ;; esac
done <<< "$said"
if [ "$member" = 1 ]; then
    rmdir "$dir/.cargo" 2>/dev/null || true
    echo "$dir is a member of this repository's workspace: cargo builds it as it is."
    exit 0
fi
echo "rdil        $tree$([ -n "$version" ] && [ "$version" != local ] && echo " (version $version)" || echo ' (the working tree)')"
echo "wrote       $dir/.cargo/config.toml"
if [ ! -f "$dir/rust-toolchain.toml" ]; then
    cp "$tree/rust-toolchain.toml" "$dir/rust-toolchain.toml"
    echo "wrote       $dir/rust-toolchain.toml (the tree's)"
elif ! cmp -s "$dir/rust-toolchain.toml" "$tree/rust-toolchain.toml"; then
    echo "kept        $dir/rust-toolchain.toml, which is not the tree's: cargo builds with the toolchain it names"
fi
