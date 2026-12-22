#!/usr/bin/env bash
# Ends what a private headless session left running: the services its buses started (the
# portals, keyrings, the accessibility bus) outlive dbus-run-session. Matched by the
# runtime directory in their environment, which only that session had.
#
#   kill-session.sh DIR        everything whose XDG_RUNTIME_DIR is DIR/run
#   kill-session.sh --orphans  everything of sessions whose directory is already gone
set -uo pipefail
[ $# -eq 1 ] || { echo "usage: kill-session.sh DIR | --orphans" >&2; exit 2; }
pids=()
for env in /proc/[0-9]*/environ; do
    pid="${env#/proc/}"
    pid="${pid%/environ}"
    [ "$pid" != $$ ] && [ -O "$env" ] || continue
    run="$(tr '\0' '\n' 2>/dev/null < "$env" | sed -n 's/^XDG_RUNTIME_DIR=//p' | head -1)"
    if [ "$1" = --orphans ]; then
        [[ "$run" =~ ^/tmp/tmp\.[A-Za-z0-9]{10}/run$ ]] && [ ! -e "${run%/run}" ] && pids+=("$pid")
    else
        [ "$run" = "$1/run" ] && pids+=("$pid")
    fi
done
[ ${#pids[@]} -eq 0 ] || kill "${pids[@]}" 2>/dev/null
echo "${#pids[@]}"
