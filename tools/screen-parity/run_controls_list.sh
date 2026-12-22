#!/bin/sh
# controls.ps1 over one list, then what differs (first_diff.py):
#   sh run_controls_list.sh <list, relative to here> [style=simple] [count=6]
cd "$(dirname "$0")" || exit 1
s=${2:-simple}
rm -f "../../target/screen-parity-controls/release/screen_run_$s.exe"
pwsh -NoProfile -File controls.ps1 -Style "$s" -Count "${3:-6}" -List "$1" -Work "out\\controls" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | grep -E '^error|scripts,|not yet|: error|LNK[0-9]' -A7 | head -80
[ -f "../../target/screen-parity-controls/release/screen_run_$s.exe" ] && python first_diff.py "out/controls/$s" 4 | grep -v ': 0 of'
