#!/usr/bin/env bash
# Makes a built Mac app into what the Mac App Store and TestFlight take: the bundle signed for distribution
# inside the App Sandbox, in a signed installer package (what `build.sh --platform macos --store` runs after
# the build).
#
#   tools/macos/store-macos.sh --app out/<app folder>-macos/<Name>.app
#       --sign "Apple Distribution: You (TEAMID)" --installer-sign "3rd Party Mac Developer Installer: You (TEAMID)"
#       --profile <App>.provisionprofile
#       [--entitlements FILE] [--sandbox LIST] [--no-encryption | --encryption] [--out FILE.pkg]
#       [--validate | --upload] [--api-key ID --api-issuer UUID]
#
# --sign             the certificate the app is signed with: "Apple Distribution: ..." (or the older
#                    "3rd Party Mac Developer Application: ...")
# --installer-sign   the certificate the package is signed with: "3rd Party Mac Developer Installer: ..."
#                    (or "Mac Installer Distribution: ...")
# --profile          the Mac App Store provisioning profile for the app's bundle id. It is embedded, and its
#                    application and team identifiers go into the entitlements (TestFlight needs them).
# --entitlements     what the app is entitled to besides the sandbox: the entitlements.plist rdilc's
#                    macos_app() wrote beside the build (push). Default: nothing.
# --sandbox LIST     the sandbox's own switches, the part of each name after com.apple.security., separated
#                    by commas. Default: network.client,files.user-selected.read-write (requests go out;
#                    files the person picks in a dialog are read and written). Others an app may want:
#                    network.server, files.downloads.read-write, print, personal-information.location.
#                    "none" for the bare sandbox.
# --no-encryption    writes ITSAppUsesNonExemptEncryption = false into the Info.plist: the app uses no
#                    encryption beyond what the system provides (HTTPS, the Keychain), so App Store Connect
#                    does not ask at each upload. --encryption writes true. Neither: the key is left out.
# --out              the package (default: <the app's folder>/../<app>-macos-store.pkg)
# --validate         asks App Store Connect to check the package, and uploads nothing
# --upload           uploads it to App Store Connect (it then shows under TestFlight). Both need
#                    --api-key and --api-issuer: an App Store Connect API key, whose AuthKey_<ID>.p8 is in
#                    ~/.appstoreconnect/private_keys/ (or ./private_keys/).
#
# The .app it is given is changed in place (its Info.plist, its signature), so run it on the build's output,
# not on something to keep. Nothing is uploaded without --upload.
#
# The App Sandbox changes what an app may do: its files live in ~/Library/Containers/<bundle id>/, it reads
# and writes elsewhere only what the person picked, it cannot start programs outside its bundle or install a
# login item by writing a LaunchAgent. Run the signed .app before uploading; see docs/RELEASE.md.
set -euo pipefail
die() { echo "store-macos: $*" >&2; exit 1; }

app='' sign='' isign='' profile='' base_ent='' sandbox='network.client,files.user-selected.read-write'
encryption='' out='' validate=0 upload=0 api_key='' api_issuer=''
while [ $# -gt 0 ]; do
    case "$1" in
        --app|--sign|--installer-sign|--profile|--entitlements|--sandbox|--out|--api-key|--api-issuer)
            [ $# -ge 2 ] || die "$1 needs a value" ;;
    esac
    case "$1" in
        --app) app="$2"; shift 2 ;;
        --sign) sign="$2"; shift 2 ;;
        --installer-sign) isign="$2"; shift 2 ;;
        --profile) profile="$2"; shift 2 ;;
        --entitlements) base_ent="$2"; shift 2 ;;
        --sandbox) sandbox="$2"; shift 2 ;;
        --no-encryption) encryption=NO; shift ;;
        --encryption) encryption=YES; shift ;;
        --out) out="$2"; shift 2 ;;
        --validate) validate=1; shift ;;
        --upload) upload=1; shift ;;
        --api-key) api_key="$2"; shift 2 ;;
        --api-issuer) api_issuer="$2"; shift 2 ;;
        *) die "unknown option $1" ;;
    esac
done
[ "$(uname -s)" = Darwin ] || die "a Mac App Store package is made on a Mac"
[ -d "$app" ] && [ -f "$app/Contents/Info.plist" ] || die "--app: no Mac application at '$app'"
[ -n "$sign" ] || die "--sign is needed: the distribution certificate (\"Apple Distribution: You (TEAMID)\"; security find-identity -v lists them)"
[ -n "$isign" ] || die "--installer-sign is needed: the installer certificate (\"3rd Party Mac Developer Installer: You (TEAMID)\")"
[ -n "$profile" ] || die "--profile is needed: the Mac App Store provisioning profile of this bundle id"
[ -f "$profile" ] || die "--profile: no file at '$profile'"
[ -z "$base_ent" ] || [ -f "$base_ent" ] || die "--entitlements: no file at '$base_ent'"
[ "$validate" = 0 ] || [ "$upload" = 0 ] || die "--validate or --upload, not both"
if [ "$validate" = 1 ] || [ "$upload" = 1 ]; then
    [ -n "$api_key" ] && [ -n "$api_issuer" ] || die "--validate and --upload need --api-key and --api-issuer (an App Store Connect API key)"
fi

pb() { /usr/libexec/PlistBuddy -c "$1" "$2"; }
plist="$app/Contents/Info.plist"
info() { plutil -extract "$1" raw -o - "$plist" 2>/dev/null || true; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

bundle_id="$(info CFBundleIdentifier)"
exe_name="$(info CFBundleExecutable)"
[ -n "$bundle_id" ] && [ -n "$exe_name" ] || die "$plist names no bundle id or no executable"
exe="$app/Contents/MacOS/$exe_name"
[ -f "$exe" ] || die "no executable at $exe"
# What the store refuses a package without.
for key in CFBundleShortVersionString CFBundleVersion LSApplicationCategoryType LSMinimumSystemVersion; do
    [ -n "$(info "$key")" ] || die "$plist has no $key, which the store requires"
done
[ -f "$app/Contents/Resources/$(info CFBundleIconFile).icns" ] || [ -f "$app/Contents/Resources/$(info CFBundleIconFile)" ] ||
    die "the app has no icon ($(info CFBundleIconFile)), which the store requires"

# --- the Info.plist: what Xcode would have written of the machine that built it ---------------------------
sdk_ver="$(xcrun --sdk macosx --show-sdk-version)"
sdk_build="$(xcrun --sdk macosx --show-sdk-build-version)"
plutil -replace DTPlatformName -string macosx "$plist"
plutil -replace DTPlatformVersion -string "$sdk_ver" "$plist"
plutil -replace DTPlatformBuild -string "$sdk_build" "$plist"
plutil -replace DTSDKName -string "macosx$sdk_ver" "$plist"
plutil -replace DTSDKBuild -string "$sdk_build" "$plist"
plutil -replace DTCompiler -string com.apple.compilers.llvm.clang.1_0 "$plist"
plutil -replace BuildMachineOSBuild -string "$(sw_vers -buildVersion)" "$plist"
plutil -replace CFBundleSupportedPlatforms -json '["MacOSX"]' "$plist"
# Xcode's version as four digits (16.2 is 1620) and its build; the command-line tools alone have neither.
if xc="$(xcodebuild -version 2>/dev/null)"; then
    xc_ver="$(printf '%s\n' "$xc" | sed -n 's/^Xcode //p' | head -1)"
    xc_build="$(printf '%s\n' "$xc" | sed -n 's/^Build version //p' | head -1)"
    IFS=. read -r xa xb xc3 <<<"$xc_ver"
    plutil -replace DTXcode -string "$(printf '%02d%d%d' "${xa:-0}" "${xb:-0}" "${xc3:-0}")" "$plist"
    [ -z "$xc_build" ] || plutil -replace DTXcodeBuild -string "$xc_build" "$plist"
else
    echo "store-macos: xcodebuild is not there (the command-line tools alone): DTXcode is left out; uploading needs the full Xcode" >&2
fi
[ -z "$encryption" ] || plutil -replace ITSAppUsesNonExemptEncryption -bool "$encryption" "$plist"

# --- the entitlements: the sandbox, its switches, and who the app is -------------------------------------
ent="$work/entitlements.plist"
empty_plist() {
    printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
        '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">' \
        '<plist version="1.0"><dict/></plist>' >"$1"
}
if [ -n "$base_ent" ]; then cp "$base_ent" "$ent"; else empty_plist "$ent"; fi
set_ent() {   # key type value
    pb "Delete :$1" "$ent" >/dev/null 2>&1 || true
    pb "Add :$1 $2 $3" "$ent"
}
set_ent com.apple.security.app-sandbox bool true
if [ "$sandbox" != none ]; then
    IFS=, read -r -a switches <<<"$sandbox"
    for s in ${switches[@]+"${switches[@]}"}; do
        case "$s" in
            '') ;;
            *[!a-z0-9.-]*) die "--sandbox: '$s' is not the end of a com.apple.security. name (network.client, files.user-selected.read-write ...)" ;;
            *) set_ent "com.apple.security.$s" bool true ;;
        esac
    done
fi
# The hardened runtime calls the microphone audio-input; the sandbox calls it microphone, and wants its own.
if pb 'Print :com.apple.security.device.audio-input' "$ent" >/dev/null 2>&1; then
    set_ent com.apple.security.device.microphone bool true
fi
# A debug build's, which the store refuses.
pb 'Delete :com.apple.security.get-task-allow' "$ent" >/dev/null 2>&1 || true

security cms -D -i "$profile" >"$work/profile.plist" || die "'$profile' is not a provisioning profile"
team="$(pb 'Print :Entitlements:com.apple.developer.team-identifier' "$work/profile.plist" 2>/dev/null || true)"
app_id="$(pb 'Print :Entitlements:com.apple.application-identifier' "$work/profile.plist" 2>/dev/null || true)"
[ -n "$team" ] && [ -n "$app_id" ] || die "'$profile' names no team or no application: is it a Mac App Store profile?"
case "$app_id" in
    "$team.$bundle_id") ;;
    "$team."*'*') app_id="$team.$bundle_id" ;;   # a wildcard profile: this app's own identifier
    *) die "'$profile' is for $app_id, and the app is $team.$bundle_id" ;;
esac
if pb 'Print :ProvisionedDevices' "$work/profile.plist" >/dev/null 2>&1; then
    echo "store-macos: warning: '$profile' lists devices: it is a development profile, and the store will refuse the package" >&2
fi
set_ent com.apple.application-identifier string "$app_id"
set_ent com.apple.developer.team-identifier string "$team"
cp "$profile" "$app/Contents/embedded.provisionprofile"

# What a helper program inside the bundle is signed with: it lives in the app's sandbox.
inherit="$work/inherit.plist"
empty_plist "$inherit"
pb 'Add :com.apple.security.app-sandbox bool true' "$inherit"
pb 'Add :com.apple.security.inherit bool true' "$inherit"

# --- the signature: everything inside first, then the bundle ----------------------------------------------
xattr -cr "$app"
find "$app/Contents" -type f ! -path "$exe" \( -name '*.dylib' -o -perm -u+x \) -print0 | while IFS= read -r -d '' f; do
    kind="$(file -b "$f")"
    case "$kind" in
        *Mach-O*executable*) codesign --force --options runtime --timestamp --sign "$sign" --entitlements "$inherit" "$f" ;;
        *Mach-O*) codesign --force --options runtime --timestamp --sign "$sign" "$f" ;;
    esac
done
codesign --force --options runtime --timestamp --sign "$sign" --entitlements "$ent" "$app"
codesign --verify --deep --strict "$app" || die "the signature does not verify"

# --- the package ---------------------------------------------------------------------------------------
if [ -z "$out" ]; then
    folder="$(cd "$(dirname "$app")" && pwd)"
    out="$(dirname "$folder")/$(basename "$folder")-store.pkg"
fi
rm -f "$out"
productbuild --component "$app" /Applications --sign "$isign" "$out"
pkgutil --check-signature "$out" >/dev/null || die "the package's signature does not verify"

printf '%-28s %s\n' 'bundle id' "$bundle_id"
printf '%-28s %s (%s)\n' 'version' "$(info CFBundleShortVersionString)" "$(info CFBundleVersion)"
printf '%-28s %s\n' 'sandbox' "$sandbox"
printf '%-28s %10s bytes\n' 'package' "$(stat -f %z "$out")"
echo "-> $out"

# --- App Store Connect -----------------------------------------------------------------------------------
if [ "$validate" = 1 ]; then
    xcrun altool --validate-app -f "$out" -t macos --apiKey "$api_key" --apiIssuer "$api_issuer"
elif [ "$upload" = 1 ]; then
    xcrun altool --upload-app -f "$out" -t macos --apiKey "$api_key" --apiIssuer "$api_issuer"
    echo "uploaded: it shows in App Store Connect, under TestFlight, once Apple has processed it"
fi
