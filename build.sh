#!/usr/bin/env bash
# Builds an rdil app: build.ps1's POSIX counterpart (DIL's build.sh).
#
#   ./build.sh [options] [app]
#
# An app is a folder with a Cargo.toml, its .dil files and its platforms' manifests, given as a
# path (app, or --project DIR), relative to the current folder or full: samples/blank,
# ../myapp. Nothing is looked up by name, and there is no default. A
# release build unless --debug.
#
# Which rdil it builds against (RDIL_VERSIONS.md): a member of this repository's workspace builds against
# this working tree; an app elsewhere names rdil's crates by version and picks the version in
# its Manifest.json ("rdil": "1.0", a selector, or "local"), installed under RDIL_HOME when it
# is not yet (tools/rdil-install).
#
#   --platform linux|macos|android   what to build for (default android)
#   --project DIR              the app (or as the one argument that is not an option)
#   --rdil-root DIR            the rdil checkout that builds the app, when it is not this one: its own build.sh
#                              takes the build over. Without it: RDIL_ROOT, the app's rdil-root.txt, else this
#                              checkout (RDIL_VERSIONS.md, "Which rdil checkout builds an app").
#   --local-rdil               this working tree's rdil, whatever Manifest.json names
#                              (RDIL_LOCAL=1 too)
#   --clean                    build the app's own crate again
#   --features a,b             cargo features of the app's
#   --debug                    symbols, unwinding, no AppImage
#   --out-dir DIR              where the result goes (default out/)
#   --variant NAME             <Platform>Manifest.<NAME>.*, or the plain one with the identity
#                              suffixed; the app's code gets it as RDIL_APP_VARIANT. 'all':
#                              every variant [package.metadata.rdil] variants lists
#   --arch x86_64|aarch64      Linux architecture (default: this machine's)
#   --no-appimage              Linux: stop at out/<app>-linux-<arch>/
#   --run                      Linux and macOS: start the result
#   --mac-arch universal|arm64|x86_64   macOS slices (default universal)
#   --no-metal                 macOS: OpenGL only (no Metal renderer)
#   --sign IDENTITY            macOS: a Developer ID signature (default ad-hoc)
#   --notarize PROFILE         macOS: notarized and stapled (xcrun notarytool's keychain profile)
#   --no-zip                   macOS: no out/<app>-macos.zip
#   --dmg                      macOS: also out/<app>-macos.dmg, signed and notarized as the app is
#   --store                    macOS: the Mac App Store's package instead, out/<app>-macos-store.pkg.
#                              --sign is then the distribution identity ("Apple Distribution: ..."),
#                              with --installer-sign ID ("3rd Party Mac Developer Installer: ...") and
#                              --profile FILE (the Mac App Store profile); --sandbox LIST,
#                              --no-encryption, and --validate or --upload with --api-key ID
#                              --api-issuer UUID. docs/RELEASE.md has the whole path.
#   --abi arm64-v8a|armeabi-v7a|x86_64   Android ABI (default: the app's AndroidManifest.json "abis", else
#                              arm64-v8a). Given, it replaces the manifest's list.
#   --min-sdk N                Android minSdk (default 24)
#   --target-sdk N             default: the app's target_sdk, else the newest installed
#   --armv7                    Android: an armeabi-v7a lane in the APK and the bundle (an app that always
#                              ships it says so itself: AndroidManifest.json, "abis": ["arm64-v8a", "armeabi-v7a"])
#   --aab                      Android: also the App Bundle (BUNDLETOOL_JAR, a JDK)
#   --install, --serial ID     Android: adb install and start (default $ANDROID_SERIAL)
#                              (signed with keys/debug.keystore, or the RDIL_KEYSTORE release key;
#                              RDIL_MAKE_DEBUG_KEY=1 makes a debug key when there is none)
#   --compiler X, --stl X      DIL's; taken and ignored (rustc, Rust's own standard library)
#
# tools/linux/bootstrap.sh and tools/macos/bootstrap.sh say what is missing.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
die() { echo "build.sh: $*" >&2; exit 1; }
usage() { sed -n '2,/^set -e/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'; }

all_args=("$@") rdil_root_arg=''

platform=android project='' app='' linux=() android=() mac=() variant='' local_rdil=0
common=()
while [ $# -gt 0 ]; do
    case "$1" in
        --platform | --project | --rdil-root | --variant | --compiler | --stl | --features | --out-dir | --arch | --mac-arch | --sign | \
        --notarize | --installer-sign | --profile | --sandbox | --api-key | --api-issuer | \
        --abi | --min-sdk | --target-sdk | --serial) [ $# -ge 2 ] || die "$1 needs a value (see --help)" ;;
    esac
    case "$1" in
        --platform) platform="$2"; shift 2 ;;
        --project) project="$2"; shift 2 ;;
        --local-rdil) local_rdil=1; shift ;;
        --rdil-root) rdil_root_arg="$2"; shift 2 ;;
        --rdil-root=*) rdil_root_arg="${1#--rdil-root=}"; shift ;;
        --variant) variant="$2"; shift 2 ;;
        --compiler | --stl) echo "$1 $2 is DIL's: rdil builds with rustc and Rust's own standard library (ignored)"; shift 2 ;;
        --clean | --debug) common+=("$1"); shift ;;
        --features | --out-dir) common+=("$1" "$2"); shift 2 ;;
        --arch) linux+=("$1" "$2"); shift 2 ;;
        --no-appimage) linux+=("$1"); shift ;;
        --run) linux+=("$1"); mac+=("$1"); shift ;;
        --mac-arch) mac+=(--arch "$2"); shift 2 ;;
        --sign | --notarize | --installer-sign | --profile | --sandbox | --api-key | --api-issuer) mac+=("$1" "$2"); shift 2 ;;
        --no-metal | --no-zip | --dmg | --store | --no-encryption | --encryption | --validate | --upload) mac+=("$1"); shift ;;
        --abi | --min-sdk | --target-sdk | --serial) android+=("$1" "$2"); shift 2 ;;
        --armv7 | --aab | --install) android+=("$1"); shift ;;
        -h | --help) usage; exit 0 ;;
        -*) die "unknown option $1 (see --help)" ;;
        *) [ -z "$app" ] || die "one app only"; app="$1"; shift ;;
    esac
done
# a debug build answers the live inspector (rdil_ui::inspect; DIL's DIL_INSPECT): rdilc's
# glue reads this, through whichever platform script builds
export RDIL_INSPECT=
case " ${common[*]:-} " in *" --debug "*) export RDIL_INSPECT=1 ;; esac
# the app: its folder, relative to the current folder or full; nothing is looked up by name
[ -z "$app" ] || [ -z "$project" ] || die "name the app once"
project="${project:-$app}"

# Which rdil checkout builds the app (RDIL_VERSIONS.md, "Which rdil checkout builds an app"):
# --rdil-root, RDIL_ROOT, the app's rdil-root.txt, else this one. Another checkout's own build.sh
# takes the build over, so its scripts and its crates go together.
. "$here/tools/rdil-root.sh"
rdil_root_found="$(resolve_rdil_root "$rdil_root_arg" "$project" "$here")" || exit 1
if [ "$rdil_root_found" != "$here" ]; then
    echo "rdil        $rdil_root_found (its build.sh builds this)"
    rest=()
    while IFS= read -r -d '' a; do rest+=("$a"); done < <(without_rdil_root ${all_args[@]+"${all_args[@]}"})
    RDIL_ROOT="$rdil_root_found" exec "$rdil_root_found/build.sh" ${rest[@]+"${rest[@]}"}
fi
[ -n "$project" ] || die "name the app: its folder, relative to the current folder or full (samples/blank, ../myapp)"
[ -f "$project/Cargo.toml" ] || die "\"$project\" is not an app folder (no Cargo.toml there)"
project="$(cd "$project" && pwd)"

export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null || die "cargo not found (tools/linux/bootstrap.sh)"
# tools/rdil-install, run from the working tree (its own toolchain, none of the caller's settings)
tool() { (cd "$here" && unset RUSTFLAGS CARGO_TARGET_DIR RUSTUP_TOOLCHAIN && cargo run -q -p rdil-install -- "$@"); }

# --variant all: each variant the Cargo.toml lists, exactly as --variant <name> builds it, then a
# table of what came out.
if [ "$variant" = all ]; then
    variants=()
    while IFS= read -r v; do [ -z "$v" ] || variants+=("$v"); done < <(tool variants "$project")
    [ ${#variants[@]} -gt 0 ] || exit 1
    echo "variants    ${variants[*]}"
    echo
    rest=()
    skip=0
    for a in "${all_args[@]}"; do
        if [ "$skip" = 1 ]; then skip=0; continue; fi
        if [ "$a" = --variant ]; then skip=1; continue; fi
        rest+=("$a")
    done
    table=() failed=0
    for v in "${variants[@]}"; do
        echo "=== $(basename "$project") --variant $v ==="
        if "${BASH_SOURCE[0]}" ${rest[@]+"${rest[@]}"} --variant "$v"; then table+=("$v ok"); else table+=("$v FAILED"); failed=1; fi
        echo
    done
    printf '%s\n' "${table[@]}"
    exit "$failed"
fi

# Which rdil: this working tree, or an installed version (installed now when it is not).
use_args=(use "$project")
[ "$local_rdil" = 0 ] || use_args+=(--local)
# (key=value lines; no associative arrays: macOS's bash is 3.2)
u_package='' u_toolchain='' u_member=1 u_manifest='' u_config='' u_target=''
while IFS='=' read -r k v; do
    case "$k" in
        package) u_package="$v" ;;
        toolchain) u_toolchain="$v" ;;
        member) u_member="$v" ;;
        manifest) u_manifest="$v" ;;
        config) u_config="$v" ;;
        target) u_target="$v" ;;
    esac
done < <(tool "${use_args[@]}")
pkg="$u_package"
[ -n "$pkg" ] || die "rdil-install use $project said nothing"
[ -z "$u_toolchain" ] || export RUSTUP_TOOLCHAIN="$u_toolchain"
export RDIL_APP_VARIANT="$variant"
if [ "$u_member" = 0 ]; then
    export RDIL_APP_MANIFEST="$u_manifest" RDIL_CARGO_CONFIG="$u_config"
fi
if [ -n "$u_target" ] && [ "$u_target" != "$here/target" ]; then
    export RDIL_TARGET_BASE="$u_target"
    [ -n "${RDIL_TARGET_DIR:-}" ] || export RDIL_TARGET_DIR="$u_target/android"
fi
var=()
[ -z "$variant" ] || var=(--variant "$variant")

# Another platform's options do nothing here (Android's on a desktop, and Linux's on Android, stop
# the build below): said, rather than left to be wondered about.
for a in ${all_args[@]+"${all_args[@]}"}; do
    case "$a" in
        --mac-arch | --no-metal | --no-zip | --sign | --notarize | --dmg | --store | --installer-sign | --profile | --sandbox | --no-encryption | --encryption | --validate | --upload | --api-key | --api-issuer) [ "$platform" = macos ] || echo "warning: $a does nothing for --platform $platform (it is macOS's)" >&2 ;;
        --arch | --no-appimage) [ "$platform" != macos ] || echo "warning: $a does nothing for --platform macos (it is Linux's; --mac-arch picks a Mac's)" >&2 ;;
    esac
done

case "$platform" in
    linux)
        [ ${#android[@]} -eq 0 ] || die "${android[0]} is Android's"
        exec "$here/tools/linux/build-linux.sh" --project "$project" --package "$pkg" ${var[@]+"${var[@]}"} ${common[@]+"${common[@]}"} ${linux[@]+"${linux[@]}"} ;;
    macos)
        [ ${#android[@]} -eq 0 ] || die "${android[0]} is Android's"
        exec "$here/tools/macos/build-macos.sh" --project "$project" --package "$pkg" ${var[@]+"${var[@]}"} ${common[@]+"${common[@]}"} ${mac[@]+"${mac[@]}"} ;;
    android)
        [ ${#linux[@]} -eq 0 ] || die "${linux[0]} is not for Android (--install starts the app on a device)"
        exec python3 -I "$here/tools/android/build_android.py" --project "$project" --package "$pkg" ${var[@]+"${var[@]}"} ${common[@]+"${common[@]}"} ${android[@]+"${android[@]}"} ;;
    *) die "--platform is linux, macos or android" ;;
esac
