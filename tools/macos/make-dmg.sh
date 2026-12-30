#!/usr/bin/env bash
# Puts a built Mac app in a disk image, the way apps are handed out outside the store: the .app beside a
# link to /Applications, compressed (what `build.sh --platform macos --dmg` runs after signing).
#
#   tools/macos/make-dmg.sh --app out/<app folder>-macos/<Name>.app [--out FILE.dmg] [--volume NAME]
#                           [--sign IDENTITY] [--notarize PROFILE]
#
# --sign      signs the image with the Developer ID Application identity the app was signed with
# --notarize  submits the image with `xcrun notarytool --keychain-profile PROFILE` and staples the ticket to
#             it, so it opens with no warning on a Mac that is offline too. Needs --sign. The .app inside
#             should be notarized and stapled already (build-macos.sh --notarize does that first).
#
# hdiutil only: no window background, no icon layout (those need Finder scripting, which a build machine
# without a desktop session does not have).
set -euo pipefail
die() { echo "make-dmg: $*" >&2; exit 1; }

app='' out='' volume='' sign='' notarize=''
while [ $# -gt 0 ]; do
    case "$1" in
        --app|--out|--volume|--sign|--notarize) [ $# -ge 2 ] || die "$1 needs a value" ;;
    esac
    case "$1" in
        --app) app="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --volume) volume="$2"; shift 2 ;;
        --sign) sign="$2"; shift 2 ;;
        --notarize) notarize="$2"; shift 2 ;;
        *) die "unknown option $1" ;;
    esac
done
[ "$(uname -s)" = Darwin ] || die "a disk image is made on a Mac"
[ -d "$app" ] || die "--app: no application at '$app'"
[ -z "$notarize" ] || [ -n "$sign" ] || die "--notarize needs --sign (a Developer ID Application identity)"

name="$(basename "$app" .app)"
[ -n "$volume" ] || volume="$name"
if [ -z "$out" ]; then
    folder="$(cd "$(dirname "$app")" && pwd)"
    out="$(dirname "$folder")/$(basename "$folder").dmg"
fi

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
ditto "$app" "$stage/$name.app"   # ditto: the signature and the symlinks survive
ln -s /Applications "$stage/Applications"
rm -f "$out"
hdiutil create -volname "$volume" -srcfolder "$stage" -fs HFS+ -format UDZO -imagekey zlib-level=9 -ov -quiet "$out"

if [ -n "$sign" ]; then
    codesign --force --timestamp --sign "$sign" "$out"
    codesign --verify "$out" || die "the image's signature does not verify"
fi
if [ -n "$notarize" ]; then
    xcrun notarytool submit "$out" --keychain-profile "$notarize" --wait
    xcrun stapler staple "$out"
fi
printf '%-28s %10s bytes\n' 'disk image' "$(stat -f %z "$out")"
echo "-> $out"
