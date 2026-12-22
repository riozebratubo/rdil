#!/usr/bin/env bash
# Says what building and testing rdil on this machine needs and what is missing, with the
# apt line that gets it. Changes nothing (DIL's tools/linux/bootstrap.sh).
#
#   tools/linux/bootstrap.sh [--android]   (--android: also what the APKs need)
set -uo pipefail
android=0
[ "${1:-}" != --android ] || android=1
export PATH="$HOME/.cargo/bin:$PATH"
rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
missing=() apt=()

ok() { printf '  ok      %-16s %s\n' "$1" "$2"; }
miss() { printf '  MISSING %-16s %s\n' "$1" "$2"; missing+=("$1"); }
need() { # <command> <apt package> <why>
    if command -v "$1" > /dev/null 2>&1; then ok "$1" "$(command -v "$1")"; else miss "$1" "$3"; apt+=("$2"); fi
}
opt() { # <command> <apt package> <why>
    if command -v "$1" > /dev/null 2>&1; then ok "$1" "$(command -v "$1")"; else printf '  --      %-16s not found (%s): %s\n' "$1" "$2" "$3"; fi
}

echo "to build"
if command -v rustup > /dev/null 2>&1; then
    channel="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$rust/rust-toolchain.toml")"
    if rustup toolchain list | grep -q "^$channel"; then
        ok toolchain "$channel"
    else
        miss toolchain "$channel: rustup toolchain install (run in rdil's folder)"
    fi
else
    miss rustup "https://rustup.rs (user-level; the version comes from rust-toolchain.toml)"
fi
need clang clang "the linker driver"
need python3 python3 "the sysroot and Android scripts"
need readelf binutils "check-glibc.sh"
need dpkg dpkg "make-sysroot.py unpacks Debian packages"
need curl curl "the AppImage runtime"
need git git "installs the rdil version an app's Manifest.json names"
opt cmake cmake "fetches PDFium, Tesseract, FFmpeg and Firebase, for the apps that use them"
need mksquashfs squashfs-tools "the AppImage"
lld="$(command -v ld.lld || true)"
shopt -s nullglob
ndk_lld=("$HOME"/android-ndk-*/android-ndk-*/toolchains/llvm/prebuilt/linux-x86_64/bin/ld.lld "$HOME"/Android/Sdk/ndk/*/toolchains/llvm/prebuilt/linux-x86_64/bin/ld.lld)
if [ -n "$lld" ]; then
    ok ld.lld "$lld"
elif [ ${#ndk_lld[@]} -gt 0 ]; then
    ok ld.lld "an NDK's"
else
    miss ld.lld "the Linux target links with lld"
    apt+=(lld)
fi
for arch in x86_64 aarch64; do
    s="$HOME/.cache/rdil/sysroot-$arch"
    if [ -d "$s/usr/include" ]; then ok "sysroot $arch" "$s"; else printf '  --      %-16s made by the first build for it (a download from deb.debian.org)\n' "sysroot $arch"; fi
done
q="$HOME/.cache/rdil/tools/qemu-aarch64-static"
if [ -x "$q" ]; then ok qemu-aarch64 "$q"; else printf '  --      %-16s made with the aarch64 sysroot; runs its builds\n' qemu-aarch64; fi

echo
echo "to test (tools/linux/headless.sh and host-test.sh)"
opt gnome-shell gnome-shell "the private headless compositor"
opt Xwayland xwayland "the X11 runs"
opt xwininfo x11-utils "input on X11"
opt dbus-run-session dbus "the private session"
if python3 -c 'import gi, PIL' 2> /dev/null; then ok "python gi, PIL" ""; else printf '  --      %-16s apt: python3-gi gir1.2-gtk-3.0 python3-pil\n' "python gi, PIL"; fi

if [ "$android" = 1 ]; then
    echo
    echo "Android (build.sh --platform android)"
    sdk="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Android/Sdk}}"
    if [ -d "$sdk" ]; then ok SDK "$sdk"; else miss SDK "set ANDROID_HOME (sdkmanager)"; fi
    newest() { [ $# -eq 0 ] || printf '%s\n' "$@" | sort -V | tail -1; }   # (by version: 9 before 10)
    ndks=("$sdk"/ndk/*)
    if [ -n "${ANDROID_NDK_HOME:-}" ] || [ ${#ndks[@]} -gt 0 ]; then ok NDK "${ANDROID_NDK_HOME:-$(newest "${ndks[@]}")}"; else miss NDK "sdkmanager \"ndk;27.0.12077973\""; fi
    bt=("$sdk"/build-tools/*)
    if [ ${#bt[@]} -gt 0 ]; then ok build-tools "$(newest "${bt[@]}")"; else miss build-tools "sdkmanager \"build-tools;35.0.0\""; fi
    jdk="$(python3 -I -B -c 'import sys; sys.path.insert(0, sys.argv[1]); import build_android; print(build_android.find_javac() or "")' "$rust/tools/android")"
    if [ -n "$jdk" ]; then ok javac "$jdk"; else miss javac "a JDK 17: apksigner, d8 and keytool need it"; apt+=(openjdk-17-jdk-headless); fi
    opt adb android-sdk-platform-tools-common "--install and deploy.sh"
    [ -n "${BUNDLETOOL_JAR:-}" ] && ok bundletool "$BUNDLETOOL_JAR" || printf '  --      %-16s BUNDLETOOL_JAR is not set: no --aab\n' bundletool
fi

echo
if [ ${#missing[@]} -gt 0 ]; then
    echo "missing: ${missing[*]}"
    [ ${#apt[@]} -eq 0 ] || echo "install: sudo apt install $(printf '%s\n' "${apt[@]}" | sort -u | tr '\n' ' ')"
    exit 1
fi
echo "everything needed is here"
