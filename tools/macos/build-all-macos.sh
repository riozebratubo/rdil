#!/usr/bin/env bash
# Builds every rdil app as a Mac application (DIL's tools/macos/build-all-macos.sh):
# tools/macos/build-all.sh, which has the options.
exec "$(dirname "${BASH_SOURCE[0]}")/build-all.sh" "$@"
