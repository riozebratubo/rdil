#!/usr/bin/env bash
# Builds every app for one platform, one after the other, one line per app (DIL's
# build-all-linux.sh and build-all-android.sh): tools/rdil-apps.py's list -- samples/, and an apps
# folder's apps with RDIL_APPS_DIR (RDIL_APPS_ONLY: only those); an app is built for a platform when its Manifest.json lists
# it (or, with no list, it has that platform's manifest), once more for each <manifest>.<variant>.
#
#   tools/linux/build-all.sh linux|android [--arch x86_64|aarch64|both] [--no-appimage] [name...]
#
# name is an app or app-variant. --arch and --no-appimage are Linux's. Logs: target/logs/.
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
platform="${1:-}"
case "$platform" in
    linux) manifest=LinuxManifest ext=json ;;
    android) manifest=AndroidManifest ext=xml ;;
    *) echo "usage: build-all.sh linux|android [--arch x86_64|aarch64|both] [--no-appimage] [name...]" >&2; exit 2 ;;
esac
shift
arch="$(uname -m)" appimage=1 names=()
while [ $# -gt 0 ]; do
    case "$1" in
        --arch) [ $# -ge 2 ] || { echo "--arch needs a value" >&2; exit 2; }; arch="$2"; shift 2 ;;
        --no-appimage) appimage=0; shift ;;
        *) names+=("$1"); shift ;;
    esac
done
archs=("$arch")
[ "$arch" != both ] || archs=(x86_64 aarch64)
[ "$platform" = linux ] || archs=(-)

apps=()
while IFS= read -r line; do apps+=("$line"); done < <(python3 -I "$root/tools/rdil-apps.py" "$platform" ${RDIL_APPS_DIR:+--apps "$RDIL_APPS_DIR"} ${RDIL_APPS_ONLY:+--apps-only})

failed=()
mkdir -p "$root/target/logs"
for a in "${archs[@]}"; do
    for entry in ${apps[@]+"${apps[@]}"}; do
        dir="${entry%%$'\t'*}" rest="${entry#*$'\t'}"
        variant="${rest%%$'\t'*}"
        name="$(basename "$dir")"
        label="$name${variant:+-$variant}"
        if [ ${#names[@]} -gt 0 ]; then
            case " ${names[*]} " in *" $name "* | *" $label "*) ;; *) continue ;; esac
        fi
        # the working tree, as DIL's build-all passes -LocalDil
        args=(--platform "$platform" --project "$dir" --local-rdil)
        [ -z "$variant" ] || args+=(--variant "$variant")
        [ "$a" = - ] || args+=(--arch "$a")
        { [ "$platform" = android ] || [ "$appimage" = 1 ]; } || args+=(--no-appimage)
        log="$root/target/logs/$platform${a#-}-$label.log"
        start=$SECONDS
        if "$root/build.sh" "${args[@]}" > "$log" 2>&1; then
            sizes="$(awk '/^binary \(stripped\)|^AppImage|^APK/ { printf "%s %s B  ", $1, $(NF-1) }' "$log")"
            printf '%-8s %-24s ok    %5ss  %s\n' "$a" "$label" $((SECONDS - start)) "$sizes"
        else
            printf '%-8s %-24s FAIL  %5ss\n' "$a" "$label" $((SECONDS - start))
            grep -E '^error|^build' "$log" | head -8 | sed 's/^/    /'
            failed+=("$a/$label")
        fi
    done
done
if [ ${#failed[@]} -gt 0 ]; then
    echo "FAILED: ${failed[*]}"
    exit 1
fi
echo "all built"
