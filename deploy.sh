#!/usr/bin/env bash
# Builds an rdil app and installs and starts it on the attached Android device.
#
#   ./deploy.sh <path/to/app> [serial] [build.sh options...]
#
# The app is its folder, relative to the current folder or full (samples/blank); nothing is
# looked up by name. serial is from `adb devices`.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
[ $# -ge 1 ] || { echo "Usage: deploy.sh <path/to/app> [serial] [build.sh options...]" >&2; exit 1; }
app="$1"
shift
serial=()
if [ $# -gt 0 ] && [ "${1#-}" = "$1" ]; then
    serial=(--serial "$1")
    shift
fi
exec "$here/build.sh" "$app" --install ${serial[@]+"${serial[@]}"} "$@"
