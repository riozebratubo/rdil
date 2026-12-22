#!/usr/bin/env bash
# Builds every app for macOS, one after the other, one line per app (DIL's
# tools/macos/build-all-macos.sh): tools/rdil-apps.py's list -- samples/, and an apps folder's
# apps with RDIL_APPS_DIR (RDIL_APPS_ONLY: only those); an app whose Manifest.json lists macos
# (or that has a MacManifest.json),
# once more for each MacManifest.<variant>.json.
#
#   tools/macos/build-all.sh [--mac-arch universal|arm64|x86_64] [--no-metal] [name...]
#
# Each goes to out/<app>-macos/ and out/<app>-macos.zip (build.sh --platform macos).
# Logs: target/logs/macos-<app>.log. Bash 3.2.
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
extra=() names=()
while [ $# -gt 0 ]; do
    case "$1" in
        --mac-arch) [ $# -ge 2 ] || { echo "--mac-arch needs a value" >&2; exit 2; }; extra+=(--mac-arch "$2"); shift 2 ;;
        --no-metal) extra+=(--no-metal); shift ;;
        *) names+=("$1"); shift ;;
    esac
done
mkdir -p "$root/target/logs"
failed=()
apps=()
while IFS= read -r line; do apps+=("$line"); done < <(python3 -I "$root/tools/rdil-apps.py" macos ${RDIL_APPS_DIR:+--apps "$RDIL_APPS_DIR"} ${RDIL_APPS_ONLY:+--apps-only})
for entry in ${apps[@]+"${apps[@]}"}; do
    dir="${entry%%$'\t'*}" rest="${entry#*$'\t'}"
    variant="${rest%%$'\t'*}"
    name="$(basename "$dir")${variant:+-$variant}"
    if [ ${#names[@]} -gt 0 ]; then
        case " ${names[*]} " in *" $name "*) ;; *) continue ;; esac
    fi
    log="$root/target/logs/macos-$name.log"
    start=$SECONDS
    var=()
    [ -z "$variant" ] || var=(--variant "$variant")
    # the working tree, as DIL's build-all passes -LocalDil
    if "$root/build.sh" --platform macos --project "$dir" --local-rdil ${var[@]+"${var[@]}"} ${extra[@]+"${extra[@]}"} >"$log" 2>&1; then
        sizes="$(awk '/^executable|^zip/ { printf "%s %s B  ", $1, $(NF-1) }' "$log")"
        printf '%-24s ok    %5ss  %s\n' "$name" $((SECONDS - start)) "$sizes"
    else
        printf '%-24s FAIL  %5ss\n' "$name" $((SECONDS - start))
        grep -E '^error|^build' "$log" | head -8 | sed 's/^/    /'
        failed+=("$name")
    fi
done
if [ ${#failed[@]} -gt 0 ]; then
    echo "FAILED: ${failed[*]}"
    exit 1
fi
echo "all built"
