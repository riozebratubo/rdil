#!/usr/bin/env bash
# Installs what building rdil apps on Linux (Debian/Ubuntu) needs: rustup and the pinned toolchain
# (rust-toolchain.toml), clang and lld, the AppImage tools, CMake (the fetched libraries); then a JDK 17 and the Android SDK with its
# build components (APKs); with --test, what the headless test runs need. Safe to run again.
#
#   ./install-deps-linux.sh [--help] [--no-android] [--test] [--video] [--dry-run]
#
#   --no-android   skip the JDK and the Android SDK
#   --test         also the test session's tools (gnome-shell, Xwayland, x11-utils, dbus, python3-gi, Pillow)
#   --video        also what FFmpeg is built with, for apps with the video feature (make, meson, ninja,
#                  pkg-config, libva-dev, libdrm-dev; nasm on x86_64): the first such build makes it once
#   --dry-run      print what would be done; change nothing
#
# The Linux sysroots are made by the first build for each architecture (under ~/.cache/rdil/). The
# Android SDK goes to $ANDROID_HOME (or $ANDROID_SDK_ROOT), else ~/Android/Sdk. docs/BUILD_ENVIRONMENT.md
# has the steps by hand; tools/linux/bootstrap.sh checks them.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
android=1 test=0 video=0 dry=0
while [ $# -gt 0 ]; do
    case "$1" in
        --no-android) android=0; shift ;;
        --test) test=1; shift ;;
        --video) video=1; shift ;;
        --dry-run) dry=1; shift ;;
        -h|--help) sed -n '2,/^set -e/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "install-deps-linux: unknown option $1 (see --help)" >&2; exit 2 ;;
    esac
done

cmdline_tools_url='https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip'
android_packages=(platform-tools "platforms;android-35" "build-tools;35.0.0" "cmake;3.22.1" "ndk;27.0.12077973")

run() { echo "   > $*"; [ "$dry" = 1 ] || "$@"; }
sudo=''; [ "$(id -u)" = 0 ] || sudo=sudo
command -v apt-get > /dev/null || { echo "install-deps-linux: apt-get not found; docs/BUILD_ENVIRONMENT.md lists the packages" >&2; exit 1; }

# (cmake: PDFium, Tesseract, FFmpeg and Firebase are fetched through `cmake -P` when an app needs them)
pkgs=(clang lld python3 binutils dpkg curl squashfs-tools unzip ca-certificates cmake git)
[ "$android" = 0 ] || pkgs+=(openjdk-17-jdk-headless)
[ "$test" = 0 ] || pkgs+=(gnome-shell xwayland x11-utils dbus python3-gi gir1.2-gtk-3.0 python3-pil)
if [ "$video" = 1 ]; then
    pkgs+=(make meson ninja-build pkg-config libva-dev libdrm-dev xz-utils)
    [ "$(uname -m)" != x86_64 ] || pkgs+=(nasm)
fi
echo "== apt: ${pkgs[*]}"
run $sudo apt-get update
run $sudo apt-get install -y "${pkgs[@]}"

echo "== rustup and the pinned toolchain (rust-toolchain.toml)"
export PATH="$HOME/.cargo/bin:$PATH"
if command -v rustup > /dev/null; then
    echo "   ok: $(command -v rustup)"
else
    echo "   > curl https://sh.rustup.rs | sh -s -- -y --default-toolchain none"
    [ "$dry" = 1 ] || curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none
fi
echo "   > rustup toolchain install   (in $here: the nightly, components and targets it pins)"
[ "$dry" = 1 ] || (cd "$here" && { rustup toolchain install || rustup show; })

if [ "$android" = 1 ]; then
    echo "== the Android SDK"
    sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
    sm="$sdk/cmdline-tools/latest/bin/sdkmanager"
    if [ ! -x "$sm" ]; then
        echo "   the command-line tools -> $sdk/cmdline-tools/latest"
        if [ "$dry" = 0 ]; then
            tmp="$(mktemp -d)"
            curl -fsSL "$cmdline_tools_url" -o "$tmp/tools.zip"
            unzip -q "$tmp/tools.zip" -d "$tmp"
            mkdir -p "$sdk/cmdline-tools"
            mv "$tmp/cmdline-tools" "$sdk/cmdline-tools/latest"
            rm -rf "$tmp"
        fi
    else
        echo "   ok: $sm"
    fi
    echo "   licences: accepted (sdkmanager --licenses)"
    [ "$dry" = 1 ] || yes | "$sm" --sdk_root="$sdk" --licenses > /dev/null || true
    run "$sm" --sdk_root="$sdk" "${android_packages[@]}"
    [ -n "${ANDROID_HOME:-}" ] || echo "   note: add  export ANDROID_HOME=\"$sdk\"  to your shell profile if build.sh does not find it"
fi

echo
echo "done; check with tools/linux/bootstrap.sh$([ "$android" = 1 ] && echo ' --android'), then ./build.sh --platform linux samples/blank"
