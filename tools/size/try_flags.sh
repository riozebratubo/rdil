#!/usr/bin/env bash
# Linux and macOS: one app built as it ships with each candidate linker / unwind flag, and what
# each saves (try_flags.ps1 and try_flags_win.ps1's sibling). Changes nothing in the tree but
# target/ and target/try-flags/: build-linux.sh and build-macos.sh put RUSTFLAGS in front of
# their own flags, and RDIL_LINUX_SIZE_FLAGS=0 has build-linux.sh leave out the three it adds
# since D93 (so "base" is the build before them, and "all" is what ships).
#
#   tools/size/try_flags.sh [app]      (default blank; a name build.sh takes)
#
# Each row rebuilds the standard library and every crate. The last row is all of them; its
# folder is left in target/try-flags/all to run.
set -euo pipefail
rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
app="${1:-blank}"
cd "$rust"
case "$(uname -s)" in
    Linux)
        args=(--platform linux --no-appimage)
        labels=(base unwind icf hash all)
        flags=('' '-Cforce-unwind-tables=no' '-Clink-arg=-Wl,--icf=all' '-Clink-arg=-Wl,--hash-style=gnu'
            '-Cforce-unwind-tables=no -Clink-arg=-Wl,--icf=all -Clink-arg=-Wl,--hash-style=gnu') ;;
    Darwin)
        args=(--platform macos --no-zip)
        labels=(base unwind)
        flags=('' '-Cforce-unwind-tables=no') ;;
    *) echo "try_flags.sh: Linux or macOS (Windows: try_flags_win.ps1)" >&2; exit 1 ;;
esac
size() { wc -c <"$1" | tr -d ' '; }
rows=()
first=''
for i in "${!labels[@]}"; do
    label="${labels[$i]}"
    out="$rust/target/try-flags/$label"
    rm -rf "$out"
    mkdir -p "$out"
    echo "== $label ${flags[$i]}"
    if ! RDIL_LINUX_SIZE_FLAGS=0 RUSTFLAGS="${flags[$i]}" ./build.sh "${args[@]}" --local-rdil --out-dir "$out" "$app" >"$out/build.log" 2>&1; then
        tail -15 "$out/build.log"
        rows+=("$(printf '%-8s failed (%s/build.log)' "$label" "$out")")
        continue
    fi
    # the program: the largest executable file of what was built (a Mac app's is in Contents/MacOS)
    exe='' most=0
    while IFS= read -r f; do
        case "$f" in *.so | *.so.* | *.dylib | *.log) continue ;; esac
        n="$(size "$f")"
        if [ "$n" -gt "$most" ]; then most="$n" exe="$f"; fi
    done < <(find "$out" -type f -perm -u+x)
    [ -n "$exe" ] || { rows+=("$(printf '%-8s no program found in %s' "$label" "$out")"); continue; }
    [ -n "$first" ] || first="$most"
    rows+=("$(printf '%-8s %10d  %+9d' "$label" "$most" "$((most - first))")")
    # a universal Mac binary: each slice too
    if [ "$(uname -s)" = Darwin ]; then
        for a in $(lipo -archs "$exe"); do
            lipo "$exe" -thin "$a" -output "$out/slice.$a" 2>/dev/null || cp "$exe" "$out/slice.$a"
            rows+=("$(printf '  %-6s %10d' "$a" "$(size "$out/slice.$a")")")
            rm -f "$out/slice.$a"
        done
    else
        size_of="$(command -v llvm-size || command -v size || true)"
        [ -z "$size_of" ] || rows+=("    $("$size_of" -A "$exe" | awk '$1 ~ /^\.(text|rodata|eh_frame|eh_frame_hdr|gcc_except_table|rela\.dyn|hash|gnu\.hash)$/ { printf "%s %s  ", $1, $2 }')")
    fi
done
echo
echo "$app, $(uname -sm), $(git rev-parse --short HEAD 2>/dev/null || echo '?')"
printf '%s\n' "${rows[@]}"
