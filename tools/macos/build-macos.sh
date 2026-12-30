#!/usr/bin/env bash
# Builds an rdil app as a Mac application (what `build.sh --platform macos` runs; DIL's
# tools/macos/build-macos.sh).
#
#   tools/macos/build-macos.sh --project DIR --package NAME [--arch universal|arm64|x86_64]
#       [--clean] [--debug] [--features a,b] [--no-metal] [--sign IDENTITY] [--notarize PROFILE]
#       [--no-zip] [--dmg] [--run] [--out-dir DIR]
#       [--store --installer-sign IDENTITY --profile FILE [--sandbox LIST]
#                [--no-encryption|--encryption] [--validate|--upload --api-key ID --api-issuer UUID]]
#
# Output: out/<app folder>-macos/<Name>.app (universal by default: arm64 + x86_64, macOS 12+),
# ad-hoc signed (an arm64 binary must carry a signature to run), and out/<app folder>-macos.zip
# (ditto, so the signature survives). --sign signs with a Developer ID identity and the
# hardened runtime instead. Metal is in unless --no-metal (OpenGL is the fallback either
# way, DIL's decision 7). --debug: this machine's architecture, the dev profile, no zip.
# --notarize submits the app with `xcrun notarytool --keychain-profile PROFILE` and staples the
# ticket; --dmg also makes out/<app folder>-macos.dmg, the app beside a link to /Applications,
# signed and notarized as the app is (tools/macos/make-dmg.sh).
#
# --store makes the Mac App Store's package instead, out/<app folder>-macos-store.pkg: --sign is
# then the distribution identity ("Apple Distribution: ..."), and the app is signed inside the
# App Sandbox with the Mac App Store profile's identifiers (tools/macos/store-macos.sh, which
# says what each option does).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rust="$(cd "$here/../.." && pwd)"
die() { echo "build-macos: $*" >&2; exit 1; }

project='' pkg='' arch=universal clean=0 debug=0 features='' metal=1 sign='' zip=1 run=0 out='' variant=''
notarize='' dmg=0 store=0 installer_sign='' profile='' store_args=()
while [ $# -gt 0 ]; do
    case "$1" in
        --variant) variant="$2"; shift 2 ;;
        --project) project="$2"; shift 2 ;;
        --package) pkg="$2"; shift 2 ;;
        --arch) arch="$2"; shift 2 ;;
        --clean) clean=1; shift ;;
        --debug) debug=1; zip=0; shift ;;
        --features) features="$2"; shift 2 ;;
        --no-metal) metal=0; shift ;;
        --sign) sign="$2"; shift 2 ;;
        --no-zip) zip=0; shift ;;
        --run) run=1; shift ;;
        --out-dir) out="$2"; shift 2 ;;
        --notarize) notarize="$2"; shift 2 ;;
        --dmg) dmg=1; shift ;;
        --store) store=1; shift ;;
        --installer-sign) installer_sign="$2"; shift 2 ;;
        --profile) profile="$2"; shift 2 ;;
        --no-encryption | --encryption | --validate | --upload) store_args+=("$1"); shift ;;
        --sandbox | --api-key | --api-issuer) store_args+=("$1" "$2"); shift 2 ;;
        *) die "unknown option $1" ;;
    esac
done
[ -z "$notarize" ] || [ -n "$sign" ] || die "--notarize needs --sign (a Developer ID Application identity)"
if [ "$store" = 1 ]; then
    [ -n "$sign" ] && [ -n "$installer_sign" ] && [ -n "$profile" ] ||
        die "--store needs --sign (\"Apple Distribution: ...\"), --installer-sign (\"3rd Party Mac Developer Installer: ...\") and --profile (a Mac App Store profile)"
    [ -z "$notarize" ] && [ "$dmg" = 0 ] || die "--store makes the store's package: --notarize and --dmg are for an app handed out outside it"
    [ "$debug" = 0 ] && [ "$run" = 0 ] || die "a --store build is not run or debugged here: its signature runs from TestFlight or the store"
else
    [ -z "$installer_sign$profile" ] && [ ${#store_args[@]} -eq 0 ] || die "--installer-sign, --profile, --sandbox, --no-encryption, --validate and --upload are for --store"
fi
[ -n "$pkg" ] && [ -d "$project" ] || die "--project and --package are needed"
[ "$(uname -s)" = Darwin ] || die "a Mac app is built on a Mac"
host_arch="$(uname -m)"
[ "$host_arch" != arm64 ] || host_arch=arm64
case "$arch" in
    universal) slices=(aarch64 x86_64) ;;
    arm64 | aarch64) slices=(aarch64) ;;
    x86_64) slices=(x86_64) ;;
    *) die "--arch is universal, arm64 or x86_64" ;;
esac
[ "$debug" = 0 ] || slices=("$([ "$host_arch" = arm64 ] && echo aarch64 || echo x86_64)")
[ -n "$out" ] || out="$rust/out"
export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null || die "cargo not found (tools/macos/bootstrap.sh)"
command -v lipo >/dev/null || die "lipo not found: Xcode's command-line tools (xcode-select --install)"
export MACOSX_DEPLOYMENT_TARGET=12.0

feat="$features"
if [ "$metal" = 1 ]; then feat="${feat:+$feat,}rdil/metal"; fi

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
quiet_patches() { sed -l -E '/was not used in the crate graph$/d; /^help: Check that the patched package version/d; /^ +(with the dependency requirements\. If the patch|what is locked in the Cargo\.lock file, run|version\. This may also occur with an optional)/d' >&2; }

cd "$rust"
built=()
for a in "${slices[@]}"; do
    triple="$a-apple-darwin"
    cargo=(build -p "$pkg" --target "$triple" --message-format json-render-diagnostics ${outside[@]+"${outside[@]}"})
    flags=''
    if [ "$debug" = 1 ]; then
        target="$base"
        profile=debug
    else
        # the standard library built again, small, and no messages for a panic that aborts
        # (DECISIONS D5, as build.ps1 and build-linux.sh have it)
        target="$base/small"
        profile=release
        cargo+=(--release -Zbuild-std=std,panic_abort -Zbuild-std-features=optimize_for_size)
        flags+=" -Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none -Zfmt-debug=none"
    fi
    [ -z "$feat" ] || cargo+=(--features "$feat")
    cargo+=(--target-dir "$target")
    [ "$clean" = 0 ] || cargo clean -p "$pkg" --target-dir "$target" --target "$triple" ${outside[@]+"${outside[@]}"}
    mkdir -p "$target"
    messages="$target/$pkg-macos-messages.json"
    # RDIL_STEPS=1 (buildall): a "[n/N]" line per unit, tools/cargo_steps.py; what cargo says of its
    # progress comes a line at a time (sed -l), not when the build has ended
    steps="$(python3 -I "$rust/tools/cargo_steps.py" --count "${cargo[@]}")"
    RUSTFLAGS="${RUSTFLAGS:-}$flags" cargo "${cargo[@]}" 2> >(quiet_patches) | python3 -I "$rust/tools/cargo_steps.py" --filter "$messages" "$steps"
    [ -f "$target/$triple/$profile/$pkg" ] || die "$target/$triple/$profile/$pkg was not written"
    built+=("$target/$triple/$profile/$pkg")
    stage="$target/$triple/$profile/$pkg.macos"
done
[ -f "$stage/Info.plist" ] || die "$stage has no Info.plist: does the app's build.rs call rdilc::build::macos_app()?"

# --- the bundle ---------------------------------------------------------------------
name="$(plutil -extract CFBundleName raw -o - "$stage/Info.plist")"
# the bundle's file name: the app's name without what a file name cannot hold ("Notify/Work
# probe" made a folder "Notify" with "Work probe.app" in it)
name="$(printf '%s' "$name" | tr '/:' '--')"
appbase=$(basename "$project")   # (named after the app's folder, as DIL's builds)
[ "$appbase" = app ] && appbase=$(basename "$(dirname "$project")")   # <name>/app: <name>
appfull="$appbase${variant:+-$variant}"
folder="$out/$appfull-macos"
[ "$debug" = 0 ] || folder="$out/$appfull-macos-debug"
app="$folder/$name.app"
rm -rf "$folder"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$stage/Info.plist" "$app/Contents/Info.plist"
# the push feature: the app's provisioning profile (rdilc's macos_app, D92 stage 4)
[ ! -f "$stage/embedded.provisionprofile" ] || cp "$stage/embedded.provisionprofile" "$app/Contents/embedded.provisionprofile"
printf 'APPL????' >"$app/Contents/PkgInfo"
cp "$stage/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
[ ! -f "$stage/dil.assets" ] || cp "$stage/dil.assets" "$app/Contents/Resources/dil.assets"
exe="$app/Contents/MacOS/$pkg"
if [ ${#built[@]} -gt 1 ]; then lipo -create "${built[@]}" -output "$exe"; else cp "${built[0]}" "$exe"; fi
chmod 755 "$exe"
# what the app's modules ship: libraries beside it (libpdfium.dylib, found through
# @executable_path), the rest -- data, a plugin's folder -- in Contents/Resources
python3 -I "$rust/tools/ship.py" "$messages" "$app/Contents/MacOS" "$app/Contents/Resources"

# --- the Mac App Store's build ------------------------------------------------------------
# store-macos.sh signs the bundle for the sandbox and makes the package (and uploads it, when
# asked). The profile it embeds is the store's, whatever the push feature staged.
if [ "$store" = 1 ]; then
    args=(--app "$app" --sign "$sign" --installer-sign "$installer_sign" --profile "$profile" --out "$out/$appfull-macos-store.pkg")
    [ ! -f "$stage/entitlements.plist" ] || args+=(--entitlements "$stage/entitlements.plist")
    exec bash "$rust/tools/macos/store-macos.sh" "${args[@]}" ${store_args[@]+"${store_args[@]}"}
fi

# --- the signature ---------------------------------------------------------------------
# what is beside the program first (its libraries, a plugin's executable): --verify --deep
# wants nested code signed
find "$app/Contents/MacOS" "$app/Contents/Resources" -type f ! -path "$exe" \( -name '*.dylib' -o -perm -u+x \) | while IFS= read -r lib; do
    file -b "$lib" | grep -q 'Mach-O' || continue
    if [ -n "$sign" ]; then codesign --force --options runtime --timestamp --sign "$sign" "$lib"; else codesign --force --sign - --timestamp=none "$lib"; fi
done
if [ -n "$sign" ]; then
    # with the entitlements the profile grants (push), when there are any
    ents=()
    [ ! -f "$stage/entitlements.plist" ] || ents=(--entitlements "$stage/entitlements.plist")
    codesign --force --options runtime --timestamp --sign "$sign" ${ents[@]+"${ents[@]}"} "$app"
else
    codesign --force --sign - --timestamp=none "$app"
fi
codesign --verify --deep --strict "$app" || die "the signature does not verify"

printf '%-28s %s\n' 'slices' "$(lipo -archs "$exe")"
printf '%-28s %10s bytes\n' 'executable' "$(stat -f %z "$exe")"
for a in "${slices[@]}"; do
    t="$a"; [ "$a" != aarch64 ] || t=arm64
    # a thin executable (one slice) is that slice; lipo -thin takes only a fat one
    if [ ${#slices[@]} -eq 1 ]; then n="$(stat -f %z "$exe")"; else n="$(lipo -thin "$t" "$exe" -output /dev/stdout 2>/dev/null | wc -c | tr -d ' ')"; fi
    printf '%-28s %10s bytes\n' "  $t slice" "$n"
done
printf '%-28s %10s bytes\n' '.app' "$(du -sk "$app" | awk '{print $1 * 1024}')"
echo "-> $app"

# Apple takes a zip to notarize: one is made for that alone, and the .app is stapled.
if [ -n "$notarize" ]; then
    z="$folder/notarize.zip"
    rm -f "$z"
    ditto -c -k --sequesterRsrc --keepParent "$app" "$z"
    xcrun notarytool submit "$z" --keychain-profile "$notarize" --wait
    xcrun stapler staple "$app"
    rm -f "$z"
fi
if [ "$dmg" = 1 ]; then
    args=(--app "$app" --out "$out/$appfull-macos.dmg")
    [ -z "$sign" ] || args+=(--sign "$sign")
    [ -z "$notarize" ] || args+=(--notarize "$notarize")
    bash "$rust/tools/macos/make-dmg.sh" "${args[@]}"
fi
if [ "$zip" = 1 ]; then
    rm -f "$out/$appfull-macos.zip"
    ditto -c -k --keepParent "$app" "$out/$appfull-macos.zip"
    printf '%-28s %10s bytes\n' 'zip' "$(stat -f %z "$out/$appfull-macos.zip")"
    echo "-> $out/$appfull-macos.zip"
fi

if [ "$run" = 1 ]; then
    open -W "$app"
fi
