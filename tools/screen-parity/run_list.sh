#!/bin/sh
# run.ps1 over one list in its own work folder, then what differs (first_diff.py):
#   sh run_list.sh <list, relative to here> <work folder> [count] [style]
cd "$(dirname "$0")" || exit 1
rm -f ../../target/screen-parity/release/screen_run.exe
pwsh -NoProfile -File run.ps1 -Count "${3:-20}" -List "$1" -Work "$2" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | grep -E '^error|scripts,|not yet|: error|LNK[0-9]' -A7 | head -80
[ -f ../../target/screen-parity/release/screen_run.exe ] && python first_diff.py "$2" 4 | grep -v ' 0 of'
