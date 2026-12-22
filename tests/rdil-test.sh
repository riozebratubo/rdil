#!/usr/bin/env bash
# One entry point for every rdil-test suite in the workspace, on Linux and the Mac (DIL's
# tests/dil-test.sh; rdil-test.ps1 is the Windows one and says more).
#
#   tests/rdil-test.sh [-f <substring>] [-t <test filter>] [-F <cargo features>] [-r]
#
# Finds every [[test]] with `harness = false`, builds them all once, runs each in turn from
# its crate's folder with its output in target/rt-logs/<suite>.log, then everything else
# `cargo test` runs as the suite "cargo". Exits with the number of suites that failed.
set -u
rust="$(cd "$(dirname "$0")/.." && pwd)"
filter="" test="" features="" release=""
while getopts "f:t:F:r" o; do
    case "$o" in
        f) filter="$OPTARG" ;;
        t) test="$OPTARG" ;;
        F) features="$OPTARG" ;;
        r) release="--release" ;;
        *) echo "usage: $0 [-f filter] [-t test] [-F features] [-r]"; exit 2 ;;
    esac
done
logs="$rust/target/rt-logs"
mkdir -p "$logs"
cd "$rust" || exit 2
feat=()
[ -n "$features" ] && feat=(--features "$features")
export PATH="$HOME/.cargo/bin:$PATH"

# the suites: <crate dir>|<crate>|<test> for every harness = false test of every package of
# the workspace; one that needs a feature is a suite only when -F names it
list_suites='
import json, os, re, sys
given = {f for f in re.split(r"[ ,]+", sys.argv[1]) if f}
for p in json.load(sys.stdin)["packages"]:
    text = open(p["manifest_path"], encoding="utf-8").read()
    for block in re.finditer(r"(?ms)^\[\[test\]\]\s*$(.*?)(?=^\[|\Z)", text):
        body = block.group(1)
        name = re.search(r"(?m)^\s*name\s*=\s*\"([^\"]+)\"", body)
        if not name or not re.search(r"(?m)^\s*harness\s*=\s*false", body):
            continue
        needs = re.search(r"(?m)^\s*required-features\s*=\s*\[(.*)\]", body)
        wanted = re.findall(r"\"([^\"]+)\"", needs.group(1)) if needs else []
        if all(f in given or p["name"] + "/" + f in given for f in wanted):
            print(os.path.dirname(p["manifest_path"]), p["name"], name.group(1), sep="|")
'
# (no mapfile: the Mac's bash is 3.2)
suites=()
while IFS= read -r line; do suites+=("$line"); done < <(cargo metadata --no-deps --format-version 1 | python3 -I -c "$list_suites" "$features")
[ ${#suites[@]} -gt 0 ] || { echo "no suites found"; exit 1; }

echo "building..."
if ! cargo test --workspace --no-run $release ${feat[@]+"${feat[@]}"} > "$logs/build.log" 2>&1; then
    tail -40 "$logs/build.log"
    echo "the build failed"
    exit 1
fi

failed=0 ran=0
run_suite() { # name, dir, command...
    local name="$1" dir="$2"; shift 2
    case "$name" in *"$filter"*) ;; *) return ;; esac
    local log="$logs/$(echo "$name" | tr '/' '_').log" start=$SECONDS
    ran=$((ran + 1))
    if (cd "$dir" && "$@") > "$log" 2>&1; then
        printf 'ok     %-44s %4d s\n' "$name" $((SECONDS - start))
    else
        printf 'FAILED %-44s %4d s\n' "$name" $((SECONDS - start))
        tail -15 "$log" | sed 's/^/       /'
        failed=$((failed + 1))
    fi
}
for s in "${suites[@]}"; do
    IFS='|' read -r dir crate name <<< "$s"
    if [ -n "$test" ]; then
        run_suite "$crate/$name" "$dir" cargo test -q $release ${feat[@]+"${feat[@]}"} -p "$crate" --test "$name" -- "$test"
    else
        run_suite "$crate/$name" "$dir" cargo test -q $release ${feat[@]+"${feat[@]}"} -p "$crate" --test "$name"
    fi
done
run_suite cargo "$rust" cargo test --workspace $release ${feat[@]+"${feat[@]}"}

echo
echo "$ran suite(s): $((ran - failed)) passed, $failed failed; logs in $logs"
exit "$failed"
