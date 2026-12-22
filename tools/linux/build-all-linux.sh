#!/usr/bin/env bash
# Builds every rdil app as a Linux application (DIL's tools/linux/build-all-linux.sh):
# tools/linux/build-all.sh linux, which has the options.
exec "$(dirname "${BASH_SOURCE[0]}")/build-all.sh" linux "$@"
