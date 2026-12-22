#!/usr/bin/env bash
# Builds every rdil app's APK (DIL's tools/linux/build-all-android.sh): tools/linux/build-all.sh
# android, which has the options.
exec "$(dirname "${BASH_SOURCE[0]}")/build-all.sh" android "$@"
