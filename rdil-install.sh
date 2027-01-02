#!/usr/bin/env bash
# Installs an rdil version: the tree of the git tag of that name, with its rdilc built, under
# ~/.rdil/<version> ($RDIL_HOME/<version> when RDIL_HOME is set). DIL's dil-install.sh.
#
#     ./rdil-install.sh 1.0.0.7
#     ./rdil-install.sh 1.0.0.7 --force
#     ./rdil-install.sh '1.*'         # a selector: the newest 1.x.x.x (RDIL_VERSIONS.md)
#     ./rdil-install.sh 1.0.0.7 --github   # the tag of rdil's GitHub repository, not this one's
#     ./rdil-install.sh 1.0.0.8 --local    # this checkout's files, as they are, as 1.0.0.8
#     ./rdil-install.sh --list
#
# A thin wrapper around tools/rdil-install (DECISIONS.md D76), which does the work -- and which
# build.sh runs on its own when an app's Manifest.json names a version not installed yet. So this is
# only needed to install ahead of time, reinstall, or look. rdil-install.ps1's header has the layout.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null || { echo "cargo not found (tools/linux/bootstrap.sh)" >&2; exit 1; }

version="" force="" list="" home="" source=""
while [ $# -gt 0 ]; do
    case "$1" in
        --force) force=1 ;;
        --list) list=1 ;;
        --github | --local) source="$1" ;;
        --home) [ $# -ge 2 ] || { echo "--home needs a folder" >&2; exit 2; }; shift; home="$1" ;;
        -h|--help) sed -n '2,14p' "$0"; exit 0 ;;
        -*) echo "unknown option $1" >&2; exit 2 ;;
        *) version="$1" ;;
    esac
    shift
done

args=()
[ -n "$home" ] && args+=(--home "$home")
tool() { (cd "$here" && unset RUSTFLAGS CARGO_TARGET_DIR RUSTUP_TOOLCHAIN && cargo run -q -p rdil-install -- "$@"); }
if [ -n "$list" ]; then
    tool ${args[@]+"${args[@]}"} list
    exit
fi
[ -n "$version" ] || { echo "usage: ./rdil-install.sh <version> [--github | --local] [--force] [--home <dir>]  |  ./rdil-install.sh --list" >&2; exit 2; }
[ -n "$force" ] && args+=(--force)
[ -n "$source" ] && args+=("$source")
tool ${args[@]+"${args[@]}"} install "$version"
