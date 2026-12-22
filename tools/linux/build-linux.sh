#!/usr/bin/env bash
# Builds an rdil app as a Linux application (what `build.sh --platform linux` runs; DIL's
# tools/linux/build-linux.sh).
#
#   tools/linux/build-linux.sh --project DIR --package NAME [--arch x86_64|aarch64] [--clean]
#       [--no-appimage] [--run] [--debug] [--features a,b] [--out-dir DIR] [--variant NAME]
#
# Output: out/<app folder>[-<variant>]-linux-<arch>/ (the program named after its id, dil.assets, the
# .desktop file and the icons) and out/<Name>-<arch>.AppImage. The program links only
# libc, libm, libdl, libpthread and librt against a Debian 11 sysroot
# (tools/linux/make-sysroot.py), so it runs on any glibc distribution from 2020 on.
# --debug: the dev profile with symbols -> out/<app folder>-linux-debug/, no AppImage.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rust="$(cd "$here/../.." && pwd)"
die() { echo "build-linux: $*" >&2; exit 1; }

project='' pkg='' arch="$(uname -m)" clean=0 appimage=1 run=0 debug=0 features='' out='' variant=''
while [ $# -gt 0 ]; do
    case "$1" in
        --variant) variant="$2"; shift 2 ;;
        --project) project="$2"; shift 2 ;;
        --package) pkg="$2"; shift 2 ;;
        --arch) arch="$2"; shift 2 ;;
        --clean) clean=1; shift ;;
        --no-appimage) appimage=0; shift ;;
        --run) run=1; shift ;;
        --debug) debug=1; appimage=0; shift ;;
        --features) features="$2"; shift 2 ;;
        --out-dir) out="$2"; shift 2 ;;
        *) die "unknown option $1" ;;
    esac
done
[ -n "$pkg" ] && [ -d "$project" ] || die "--project and --package are needed"
case "$arch" in x86_64 | aarch64) ;; *) die "--arch is x86_64 or aarch64" ;; esac
[ -n "$out" ] || out="$rust/out"
export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null || die "cargo not found (tools/linux/bootstrap.sh)"
command -v clang >/dev/null || die "clang not found (tools/linux/bootstrap.sh)"

# --- the sysroot and the linker -------------------------------------------------
sysroot="${RDIL_SYSROOT:-$HOME/.cache/rdil/sysroot-$arch}"
if [ ! -d "$sysroot/usr/include" ]; then
    echo "making the $arch sysroot (Debian 11) ..."
    extra=()
    [ "$arch" = "$(uname -m)" ] || extra=(--qemu --runtime)
    python3 -I "$here/make-sysroot.py" "$arch" --dest "$sysroot" "${extra[@]}"
fi
gcc_dir="$(ls -d "$sysroot/usr/lib/gcc/$arch-linux-gnu"/* 2>/dev/null | sort -V | tail -1)"
[ -n "$gcc_dir" ] || die "the sysroot at $sysroot has no gcc folder (delete it and build again)"
shopt -s nullglob
lld="$(command -v ld.lld || true)"
if [ -z "$lld" ]; then
    # an NDK's: the one ANDROID_NDK_HOME names, else the newest
    lld="${ANDROID_NDK_HOME:-}/toolchains/llvm/prebuilt/linux-x86_64/bin/ld.lld"
    if [ ! -x "$lld" ]; then
        candidates=("$HOME"/android-ndk-*/android-ndk-*/toolchains/llvm/prebuilt/linux-x86_64/bin/ld.lld
            "$HOME"/Android/Sdk/ndk/*/toolchains/llvm/prebuilt/linux-x86_64/bin/ld.lld)
        [ ${#candidates[@]} -eq 0 ] || lld="$(printf '%s\n' "${candidates[@]}" | sort -V | tail -1)"
    fi
fi
[ -x "$lld" ] || die "ld.lld not found (apt install lld, or point ANDROID_NDK_HOME at an NDK)"
shopt -u nullglob

triple="$arch-unknown-linux-gnu"
link=(--target="$arch-linux-gnu" --sysroot="$sysroot" --gcc-install-dir="$gcc_dir" -fuse-ld=lld --ld-path="$lld" -Wl,--as-needed -Wl,-z,relro -Wl,-z,now)
flags=''
for a in "${link[@]}"; do flags+=" -Clink-arg=$a"; done
upper="$(echo "$triple" | tr 'a-z-' 'A-Z_')"
export "CARGO_TARGET_${upper}_LINKER=clang"

# --- cargo ------------------------------------------------------------------------
# build.sh hands over the variant (RDIL_APP_VARIANT), and for an app outside this repository's workspace its
# manifest, the config patching rdil's crates to the tree its Manifest.json picks and that tree's
# target folder (DECISIONS D76)
[ -z "$variant" ] || export RDIL_APP_VARIANT="$variant"
base="${RDIL_TARGET_BASE:-$rust/target}"
outside=()
[ -z "${RDIL_APP_MANIFEST:-}" ] || outside+=(--manifest-path "$RDIL_APP_MANIFEST")
[ -z "${RDIL_CARGO_CONFIG:-}" ] || outside+=(--config "$RDIL_CARGO_CONFIG")
# What cargo says of the config's patches when -Zbuild-std resolves the standard library's own
# workspace with them (tools/rdil-install/use.ps1's Test-RdilPatchNoise): left out.
quiet_patches() { sed -u -E '/was not used in the crate graph$/d; /^help: Check that the patched package version/d; /^ +(with the dependency requirements\. If the patch|what is locked in the Cargo\.lock file, run|version\. This may also occur with an optional)/d' >&2; }
cargo=(build -p "$pkg" --target "$triple" --message-format json-render-diagnostics ${outside[@]+"${outside[@]}"})
if [ "$debug" = 1 ]; then
    target="$base"
    profile=debug
else
    # the standard library built again, small, and no messages for a panic that aborts
    # (DECISIONS D5, as build.ps1 has it): a target folder of its own
    target="$base/small"
    profile=release
    cargo+=(--release -Zbuild-std=std,panic_abort -Zbuild-std-features=optimize_for_size)
    flags+=" -Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none -Zfmt-debug=none"
    # nothing walks the stack of a program whose panics abort; and the linker's share, as DIL's
    # dil_linux.cmake and the Android build have it (DECISIONS D93)
    # (RDIL_LINUX_SIZE_FLAGS=0 leaves them out: tools/size/try_flags.sh measures each)
    [ "${RDIL_LINUX_SIZE_FLAGS:-1}" = 0 ] || flags+=" -Cforce-unwind-tables=no -Clink-arg=-Wl,--icf=all -Clink-arg=-Wl,--hash-style=gnu"
fi
[ -z "$features" ] || cargo+=(--features "$features")
cargo+=(--target-dir "$target")
cd "$rust"
[ "$clean" = 0 ] || cargo clean -p "$pkg" --target-dir "$target" ${outside[@]+"${outside[@]}"}
# CARGO_TARGET_<T>_RUSTFLAGS would be lost to a set RUSTFLAGS, so RUSTFLAGS it is; the JSON
# messages kept for what ships beside the program (tools/ship.py)
mkdir -p "$target"
messages="$target/$pkg-linux-messages.json"
# RDIL_STEPS=1 (buildall): a "[n/N]" line per unit, tools/cargo_steps.py; what cargo says of its
# progress comes a line at a time (sed -u), not when the build has ended
steps="$(python3 -I "$rust/tools/cargo_steps.py" --count "${cargo[@]}")"
RUSTFLAGS="${RUSTFLAGS:-}$flags" cargo "${cargo[@]}" 2> >(quiet_patches) | python3 -I "$rust/tools/cargo_steps.py" --filter "$messages" "$steps"

built="$target/$triple/$profile"
stage="$built/$pkg.linux"
[ -f "$built/$pkg" ] || die "$built/$pkg was not written"
shopt -s nullglob
entries=("$stage"/*.desktop)
shopt -u nullglob
[ ${#entries[@]} -eq 1 ] || die "$stage has no .desktop file: does the app's build.rs call rdilc::build::linux_app()?"
id="$(basename "${entries[0]}" .desktop)"

# --- the folder ---------------------------------------------------------------------
suffix="$arch"
[ "$debug" = 0 ] || suffix=debug
appbase=$(basename "$project")
[ "$appbase" = app ] && appbase=$(basename "$(dirname "$project")")   # <name>/app: <name>
folder="$out/$appbase${variant:+-$variant}-linux-$suffix"
rm -rf "$folder"
mkdir -p "$folder"
cp -R "$stage/." "$folder/"
rm -f "$folder/.icon-source"
cp "$built/$pkg" "$folder/$id"
chmod 755 "$folder/$id"
# what the app's modules ship beside it (libpdfium.so, FFmpeg's libraries; rdil_ship.txt)
python3 -I "$rust/tools/ship.py" "$messages" "$folder"
if [ "$debug" = 1 ]; then
    echo "-> $folder (debug)"
else
    "$here/check-glibc.sh" "$folder/$id"
    printf '%-28s %10s bytes\n' 'binary (stripped)' "$(stat -c %s "$folder/$id")"
    echo "-> $folder"
fi

if [ "$appimage" = 1 ]; then
    name="$(sed -n 's/^Name=//p' "$folder/$id.desktop" | head -1)"
    safe="$(printf '%s' "$name" | tr -c 'A-Za-z0-9._-' '-' | sed 's/--*/-/g; s/^-//; s/-$//')"
    image="$out/${safe:-$id}-$arch.AppImage"
    "$here/make-appimage.sh" "$folder" "$arch" "$target/appimage/$pkg${variant:+-$variant}-$arch" "$image"
    printf '%-28s %10s bytes\n' 'AppImage' "$(stat -c %s "$image")"
    echo "-> $image"
fi

if [ "$run" = 1 ]; then
    [ "$arch" = "$(uname -m)" ] || die "--run only runs this machine's architecture"
    exec "$folder/$id"
fi
