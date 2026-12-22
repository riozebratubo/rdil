#!/usr/bin/env bash
# Fails when an ELF file needs a glibc symbol version newer than 2.31 (the baseline), or a
# shared library outside libc/libm/libdl/libpthread/librt/ld.so: everything a desktop app
# uses is dlopen'ed, but for libpdfium.so, which ships beside the binary (DIL's
# tools/linux/check-glibc.sh).
#
#   tools/linux/check-glibc.sh <elf>...
set -uo pipefail
max="${DIL_GLIBC_MAX:-2.31}"
command -v readelf >/dev/null || { echo "check-glibc: no readelf (apt install binutils)" >&2; exit 2; }
rc=0
for f in "$@"; do
    syms="$(readelf -W --dyn-syms "$f" 2>/dev/null)" && dyn="$(readelf -d "$f" 2>/dev/null)" || { echo "check-glibc: cannot read $f" >&2; rc=1; continue; }
    bad=''
    for v in $(grep -o 'GLIBC_[0-9.]*' <<<"$syms" | sed 's/GLIBC_//' | sort -uV); do
        [ "$(printf '%s\n%s\n' "$v" "$max" | sort -V | tail -1)" = "$max" ] || bad+=" GLIBC_$v"
    done
    needed="$(sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' <<<"$dyn" |
        grep -Ev '^(libc\.so\.6|libm\.so\.6|libdl\.so\.2|libpthread\.so\.0|librt\.so\.1|ld-linux-.*\.so\.[0-9]+|libpdfium\.so)$' || true)"
    if [ -n "$bad$needed" ]; then
        echo "check-glibc: $f"
        [ -z "$bad" ] || echo "  needs newer than GLIBC_$max:$bad"
        [ -z "$needed" ] || echo "  links shared libraries it must dlopen instead: $(echo $needed)"
        rc=1
    else
        echo "check-glibc: $f ok (glibc <= $max, libc/libm/libdl/libpthread/librt only)"
    fi
done
exit $rc
