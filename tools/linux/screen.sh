#!/usr/bin/env bash
# A picture of the whole screen of the headless compositor (inside headless.sh only).
#   tools/linux/screen.sh FILE.png
set -eu
[ -n "${RDIL_HEADLESS_TMP:-}" ] || { echo "screen.sh: only inside headless.sh (never the real desktop)" >&2; exit 2; }
out="$(realpath -m "$1")"
gdbus call --session --dest org.gnome.Shell.Screenshot --object-path /org/gnome/Shell/Screenshot \
    --method org.gnome.Shell.Screenshot.Screenshot false false "$out" >/dev/null
