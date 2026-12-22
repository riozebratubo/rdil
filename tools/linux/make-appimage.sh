#!/usr/bin/env bash
# Wraps a built app folder as a type-2 AppImage (DIL's tools/linux/make-appimage.sh).
#
#   tools/linux/make-appimage.sh <folder> <arch> <work dir> <out file>
#
# AppDir: usr/bin/<id> (+ what ships beside it), AppRun -> usr/bin/<id>, the .desktop file
# and icon at the root and under usr/share. Packed with mksquashfs (zstd) and the static
# type-2 runtime, which needs no libfuse2 on the target (pinned release, SHA-256 in
# tools/linux/appimage-runtime.sha256, cached in ~/.cache/rdil/appimage).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
die() { echo "make-appimage: $*" >&2; exit 1; }
[ $# -eq 4 ] || die "usage: make-appimage.sh <folder> <arch> <work dir> <out file>"
folder="$1" arch="$2" work="$3" image="$4"
command -v mksquashfs >/dev/null || die "mksquashfs not found (apt install squashfs-tools)"
shopt -s nullglob
entries=("$folder"/*.desktop)
[ ${#entries[@]} -eq 1 ] || die "$folder holds no single .desktop file"
id="$(basename "${entries[0]}" .desktop)"
[ -f "$folder/$id" ] || die "no program $folder/$id"

cache="$HOME/.cache/rdil/appimage"
mkdir -p "$cache" "$work"
rt="$cache/runtime-$arch"
want="$(awk -v f="runtime-$arch" '$2 == f { print $1 }' "$here/appimage-runtime.sha256")"
[ -n "$want" ] || die "no pinned runtime for $arch"
if [ ! -f "$rt" ]; then
    echo "fetching the AppImage runtime ($arch) ..."
    curl -fsSL -o "$rt.part" "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$arch"
    mv "$rt.part" "$rt"
fi
got="$(sha256sum "$rt" | cut -d' ' -f1)"
[ "$got" = "$want" ] || { rm -f "$rt"; die "runtime-$arch: SHA-256 mismatch (got $got, pinned $want)"; }

appdir="$work/AppDir"
rm -rf "$appdir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/share/applications"
for f in "$folder"/*; do
    case "$f" in */icons | *.desktop | */"$id.png") ;; *) cp -a "$f" "$appdir/usr/bin/" ;; esac
done
ln -s "usr/bin/$id" "$appdir/AppRun"
cp "$folder/$id.desktop" "$appdir/"
cp "$folder/$id.desktop" "$appdir/usr/share/applications/"
cp "$folder/$id.png" "$appdir/$id.png"
cp "$folder/$id.png" "$appdir/.DirIcon"
[ ! -d "$folder/icons" ] || cp -a "$folder/icons" "$appdir/usr/share/"

rm -f "$work/app.squashfs" "$image"
mksquashfs "$appdir" "$work/app.squashfs" -root-owned -noappend -comp zstd -Xcompression-level 19 -quiet -no-progress >/dev/null
cat "$rt" "$work/app.squashfs" > "$image"
chmod 755 "$image"
