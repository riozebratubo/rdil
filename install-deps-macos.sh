#!/usr/bin/env bash
# Installs what building rdil apps on a Mac needs: Xcode's command-line tools (the linker and the macOS
# SDK), rustup and the pinned toolchain (rust-toolchain.toml); then a JDK 17 and the Android SDK with its
# build components (APKs); and Pillow (some test suites). Safe to run again.
#
#   ./install-deps-macos.sh [--help] [--no-android] [--no-extras] [--video] [--dry-run]
#
#   --video   also what FFmpeg is built with, for apps with the video feature (meson, ninja,
#             pkg-config; nasm on Intel)
# The extras include CMake, which PDFium, Tesseract and FFmpeg are fetched through.
#
# The Android part, the extras and --video need Homebrew (https://brew.sh); it says so and stops if it is missing.
# docs/BUILD_ENVIRONMENT.md (Part 4) has the steps by hand; tools/macos/bootstrap.sh checks them.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
android=1 extras=1 video=0 dry=0
while [ $# -gt 0 ]; do
    case "$1" in
        --no-android) android=0; shift ;;
        --no-extras) extras=0; shift ;;
        --video) video=1; shift ;;
        --dry-run) dry=1; shift ;;
        -h|--help) sed -n '2,/^set -e/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "install-deps-macos: unknown option $1 (see --help)" >&2; exit 2 ;;
    esac
done
android_packages=(platform-tools "platforms;android-35" "build-tools;35.0.0" "cmake;3.22.1" "ndk;27.3.13750724")
run() { echo "   > $*"; [ "$dry" = 1 ] || "$@"; }

echo "== Xcode's command-line tools"
if xcode-select -p > /dev/null 2>&1; then
    echo "   ok: $(xcode-select -p)"
else
    run xcode-select --install
    echo "   finish the installer that opened, then run this script again"
    [ "$dry" = 1 ] || exit 1
fi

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

if [ "$android" = 1 ] || [ "$extras" = 1 ] || [ "$video" = 1 ]; then
    command -v brew > /dev/null || { echo "install-deps-macos: Homebrew is needed for the rest: https://brew.sh" >&2; exit 1; }
fi
brew_install() {
    local f todo=()
    for f in "$@"; do brew list --formula "$f" > /dev/null 2>&1 && echo "   ok: $f" || todo+=("$f"); done
    [ ${#todo[@]} -eq 0 ] || run brew install "${todo[@]}"
}
# Pillow for the python3 on PATH. Homebrew's Python refuses pip installs (PEP 668) and takes Homebrew's
# own package; and only some test suites want it, so no Pillow is a note rather than the end of the script.
install_pillow() {
    if python3 -c 'import PIL' > /dev/null 2>&1; then echo "   ok: Pillow"; return; fi
    if [ "$dry" = 1 ]; then echo "   > python3 -m pip install --user pillow   (or: brew install pillow)"; return; fi
    echo "   > python3 -m pip install --user pillow"
    python3 -m pip install --user pillow > /dev/null 2>&1 || brew_install pillow || true
    python3 -c 'import PIL' > /dev/null 2>&1 \
        || echo "   note: no Pillow for $(command -v python3): the test suites that draw images with it will not run"
}

if [ "$android" = 1 ]; then
    echo "== JDK 17"
    brew_install openjdk@17
    echo "== the Android SDK"
    if brew list --cask android-commandlinetools > /dev/null 2>&1; then echo "   ok: android-commandlinetools"
    else run brew install --cask android-commandlinetools; fi
    sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
    export JAVA_HOME="${JAVA_HOME:-$(brew --prefix)/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home}"
    sm="$(command -v sdkmanager || echo "$(brew --prefix)/bin/sdkmanager")"
    echo "   licences: accepted (sdkmanager --licenses)"
    [ "$dry" = 1 ] || yes | "$sm" --sdk_root="$sdk" --licenses > /dev/null || true
    run "$sm" --sdk_root="$sdk" "${android_packages[@]}"
fi

if [ "$extras" = 1 ] || [ "$video" = 1 ]; then
    echo "== CMake (PDFium, Tesseract and FFmpeg are fetched through it, when an app needs them)"
    brew_install cmake
fi

if [ "$video" = 1 ]; then
    echo "== FFmpeg's build tools (the first app with video builds it once)"
    brew_install meson ninja pkg-config
    [ "$(uname -m)" != x86_64 ] || brew_install nasm
fi

if [ "$extras" = 1 ]; then
    echo "== Pillow (some test suites draw their images with it)"
    install_pillow
    echo "   (the Metal toolchain, for tools/macos/msl-cases.sh only: xcodebuild -downloadComponent MetalToolchain)"
fi

echo
echo "done; check with tools/macos/bootstrap.sh, then ./build.sh --platform macos samples/blank"
