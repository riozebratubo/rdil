#!/usr/bin/env bash
# Builds the rdil command-line tool (tools/rdil-cli) for this desktop and puts it here, at the root of
# the checkout: rdil-linux-<arch> or rdil-macos, so that a checkout two systems share holds both.
# The Linux/macOS counterpart of update-rdil-cli.ps1.
#
#   ./update-rdil-cli.sh [--clean]
#
# The copy there is replaced. It is not in git: each machine builds its own. The tool works with the rdil
# checkout it is in, so don't copy it: link to it, as rdil, from a folder on PATH.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
unset RUSTFLAGS CARGO_TARGET_DIR CARGO_BUILD_TARGET RUSTUP_TOOLCHAIN
case "$(uname -s)" in
    Darwin) dest="$here/rdil-macos" ;;
    *)      dest="$here/rdil-linux-$(uname -m)" ;;
esac

command -v cargo >/dev/null || { echo "update-rdil-cli.sh: cargo not found (tools/linux/bootstrap.sh, tools/macos/bootstrap.sh)" >&2; exit 1; }

while [ $# -gt 0 ]; do
    case "$1" in
        --clean) (cd "$here" && cargo clean -q --release -p rdil-cli -p rdil-install) ;;
        -h|--help) sed -n '2,9p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "update-rdil-cli.sh: unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

(cd "$here" && cargo build --offline --release -p rdil-cli)

# Beside it, then renamed over it: an rdil that is running keeps its own file.
cp -f "$here/target/release/rdil-cli" "$dest.new"
chmod 755 "$dest.new"
mv -f "$dest.new" "$dest"

echo
echo "-> $dest"
command -v rdil >/dev/null || echo "   (to run it as rdil: ln -s \"$dest\" ~/.local/bin/rdil, or in another folder on PATH)"
