#!/usr/bin/env bash
# Screenshots of every built Linux app (DIL's tools/linux/linux-shots.sh), taken inside
# tools/linux/headless.sh so nothing appears on the desktop, at scale 1 and without window
# frames. Build them first (tools/linux/build-all.sh linux). A picture that is one colour
# all over fails. With --windows-shots DIR, compares them to the Windows builds' shots
# (same file names) with tools/windows/compare-shots.py.
#
#   tools/linux/linux-shots.sh [--arch x86_64|aarch64] [--backend wayland|x11] [--renderer gl|vulkan]
#                              [--windows-shots DIR] [--from DIR] [app...]
#
# Without --backend or --renderer: Wayland and X11 with OpenGL, then Wayland with Vulkan.
# Pictures and logs: target/linux-shots/<arch>-<backend>-<renderer>/. An app is named by
# its crate (blank, multiwin). --from DIR shoots the builds in DIR instead (DIL's ../out, to
# compare the two), into folders ending in -from.
set -uo pipefail
rust="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
arch="$(uname -m)" backend='' renderer='' winshots='' from='' apps=()
while [ $# -gt 0 ]; do
    case "$1" in
        --arch) arch="$2"; shift 2 ;;
        --backend) backend="$2"; shift 2 ;;
        --renderer) renderer="$2"; shift 2 ;;
        --windows-shots) winshots="$2"; shift 2 ;;
        --from) from="$(cd "$2" && pwd)"; shift 2 ;;
        --inside) shift; inside=1 ;;
        *) apps+=("$1"); shift ;;
    esac
done

if [ -z "${inside:-}" ]; then
    if [ -n "$backend$renderer" ]; then
        runs=("${backend:-wayland} ${renderer:-gl}")
    else
        runs=("wayland gl" "x11 gl" "wayland vulkan")
    fi
    fail=0
    for r in "${runs[@]}"; do
        read -r b g <<< "$r"
        echo "== $arch, $b, $g"
        x11=()
        [ "$b" = x11 ] && x11=(--x11)
        log="$(mktemp)"
        "$rust/tools/linux/headless.sh" "${x11[@]}" -- "$0" --inside --arch "$arch" --backend "$b" --renderer "$g" ${from:+--from "$from"} "${apps[@]}" 2>"$log" || fail=$((fail + 1))
        rm -f "$log"
        if [ -n "$winshots" ]; then
            python3 -I "$rust/from-dil/tools/windows/compare-shots.py" "$winshots" "$rust/target/linux-shots/$arch-$b-$g${from:+-from}" --tolerance 2 --fraction 0.001 || fail=$((fail + 1))
        fi
    done
    echo "shots in $rust/target/linux-shots"
    exit "$fail"
fi

# The skip table (DIL's dtest-skips.txt): what is known not to run, and why.
if [ "$renderer" = vulkan ] && [ "$arch" != "$(uname -m)" ]; then
    echo "skipped: Vulkan under qemu-$arch crashes inside vkEnumeratePhysicalDevices (Debian 11's lavapipe); not run on real $arch"
    exit 0
fi
out="$rust/target/linux-shots/$arch-$backend-$renderer${from:+-from}"
rm -rf "$out"
mkdir -p "$out"
cache="${XDG_CACHE_HOME_HOST:-$HOME/.cache}/rdil"
fail=0 shot=0
for d in "${from:-$rust/out}"/*-linux-"$arch"; do
    [ -d "$d" ] || continue
    app="$(basename "$d")"
    app="${app%-linux-$arch}"
    if [ ${#apps[@]} -gt 0 ]; then case " ${apps[*]} " in *" $app "*) ;; *) continue ;; esac; fi
    bin="$(find "$d" -maxdepth 1 -type f -perm -u+x | head -1)"
    [ -n "$bin" ] || continue
    run=("$bin")
    [ "$arch" = "$(uname -m)" ] || run=("$cache/tools/qemu-$arch-static" -L "$cache/sysroot-$arch" "$bin")
    # a fresh data folder: no remembered size or settings from an earlier run
    data="$(mktemp -d)"
    if XDG_DATA_HOME="$data" XDG_CACHE_HOME="$data/cache" DIL_DECORATIONS=none DIL_FORCE_SCALE=1 DIL_VULKAN_DEVICE=lavapipe \
        timeout -s KILL 120 "${run[@]}" --backend "$backend" --renderer "$renderer" --shot "$out/$app.bmp" --shot-frames 12 > "$out/$app.log" 2>&1 &&
        python3 -I -c 'import sys; from PIL import Image; e = Image.open(sys.argv[1]).convert("RGB").getextrema(); sys.exit(all(a == b for a, b in e))' "$out/$app.bmp"; then
        printf '%-20s shot  %s\n' "$app" "$(sed -n 's/.*wrote .*(\(.*\))$/\1/p' "$out/$app.log")"
        shot=$((shot + 1))
    else
        printf '%-20s FAIL  (see %s)\n' "$app" "$out/$app.log"
        fail=$((fail + 1))
    fi
    rm -rf "$data"
done
[ $((shot + fail)) -gt 0 ] || { echo "no built app for $arch under $rust/out (tools/linux/build-all.sh linux)"; exit 1; }
echo "$shot of $((shot + fail)) shot"
exit "$fail"
