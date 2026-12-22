#!/usr/bin/env bash
# Builds dil::video's FFmpeg: decode-only, LGPL, shared, with dav1d (static,
# with its assembly) inside libavcodec for software AV1. fetch_ffmpeg.cmake runs
# it once per platform; it can also be run by hand.
#
#     build_ffmpeg.sh <ffmpeg.tar.xz> <dav1d.tar.xz> <install prefix> <work dir>
#     build_ffmpeg.sh ... <work dir> android <abi> <ndk dir> <api level>
#     build_ffmpeg.sh ... <work dir> ios <device|simulator> "<archs>" <min iOS>
#
# Windows: run under MSYS2's UCRT64 environment (gcc, meson, ninja, nasm,
# pkgconf, make, diffutils). The DLLs are plain C and loaded at run time, so
# being built by gcc does not matter to an app built by clang or MSVC.
# Linux: run natively (x86_64 or aarch64): gcc or clang, make, meson, ninja,
# pkg-config, libva-dev, libdrm-dev, and nasm on x86_64. libva and libdrm are
# copied beside the FFmpeg libraries, so they load on a machine without them.
# macOS: run natively (x86_64 or arm64): Xcode's command line tools, meson,
# ninja, pkg-config, and nasm on x86_64 (Homebrew's). VideoToolbox decodes on
# the GPU; the dylibs are named @rpath/lib<name>.<major>.dylib (D92 stage 4).
#
# Android (D92 stage 4): cross-compiled with the NDK's clang, from any of the
# three hosts (on Windows under MSYS2 as above); MediaCodec's decoders beside
# the software ones, through libmediandk (no JNI), and shared libraries named
# lib<name>.so, as an APK holds them.
#
# iOS (D92 stage 4, the user's pick): on the Mac, Xcode's clang against the iOS or the
# Simulator SDK, an architecture at a time and lipo'd together; each library
# wrapped as an embedded .framework (libavcodec.framework/libavcodec, named
# @rpath/<name>.framework/<name>), as iOS takes no loose dylib and the LGPL wants
# the library replaceable.
#
# The component lists are the agreed ones.
set -euo pipefail

to_unix() { if command -v cygpath >/dev/null 2>&1; then cygpath -u "$1"; else printf '%s\n' "$1"; fi; }
ffmpeg_tar="$(to_unix "$1")"
dav1d_tar="$(to_unix "$2")"
prefix="$(to_unix "$3")"
work="$(to_unix "$4")"
android_abi=""
ios_sdk=""
if [ "${5:-}" = android ]; then
    android_abi="$6"; ndk="$(to_unix "$7")"; api="$8"
elif [ "${5:-}" = ios ]; then
    ios_sdk="$6"; ios_archs="$7"; ios_min="$8"
    if [ "$(printf '%s' "$ios_archs" | wc -w)" -gt 1 ]; then
        # one build an architecture, then each framework's binary lipo'd together
        first=""
        for a in $ios_archs; do
            bash "$0" "$1" "$2" "$prefix-$a" "$work-$a" ios "$ios_sdk" "$a" "$ios_min"
            [ -n "$first" ] || first="$prefix-$a"
        done
        rm -rf "$prefix"; mkdir -p "$prefix/ship"
        cp -R "$first/include" "$prefix/include"
        for fw in "$first"/ship/*.framework; do
            n="$(basename "$fw" .framework)"
            cp -R "$fw" "$prefix/ship/"
            slices=(); for a in $ios_archs; do slices+=("$prefix-$a/ship/$n.framework/$n"); done
            lipo -create "${slices[@]}" -output "$prefix/ship/$n.framework/$n"
        done
        echo "built: $prefix"
        exit 0
    fi
fi
jobs="$(nproc 2>/dev/null || sysctl -n hw.ncpu)"

case "$(uname -s)" in
    MINGW*|MSYS*) platform=windows; ndk_host=windows-x86_64 ;;
    Linux)        platform=linux; ndk_host=linux-x86_64 ;;
    Darwin)       platform=macos; ndk_host=darwin-x86_64 ;;
    *) echo "build_ffmpeg.sh: Windows (MSYS2), Linux and macOS only" >&2; exit 1 ;;
esac

arch="$(uname -m)"
if [ -n "$ios_sdk" ]; then
    platform=ios
    case "$ios_archs" in arm64) arch=aarch64 ;; x86_64) arch=x86_64 ;; *) echo "build_ffmpeg.sh: iOS arm64 or x86_64, not $ios_archs" >&2; exit 1 ;; esac
    sdk_name=iphoneos; triple="arm64-apple-ios$ios_min"
    if [ "$ios_sdk" = simulator ]; then sdk_name=iphonesimulator; triple="$ios_archs-apple-ios$ios_min-simulator"; fi
    sysroot="$(xcrun --sdk "$sdk_name" --show-sdk-path)"
    ios_cc="$(xcrun --sdk "$sdk_name" -f clang)"
elif [ -n "$android_abi" ]; then
    platform=android
    case "$android_abi" in
        arm64-v8a)   arch=aarch64; triple=aarch64-linux-android; cpu=armv8-a; meson_cpu=aarch64 ;;
        armeabi-v7a) arch=arm; triple=armv7a-linux-androideabi; cpu=armv7-a; meson_cpu=arm ;;
        x86_64)      arch=x86_64; triple=x86_64-linux-android; cpu=x86-64; meson_cpu=x86_64 ;;
        *) echo "build_ffmpeg.sh: Android arm64-v8a, armeabi-v7a and x86_64 only, not $android_abi" >&2; exit 1 ;;
    esac
    tc="$ndk/toolchains/llvm/prebuilt/$ndk_host"
    exe=""; [ "$ndk_host" = windows-x86_64 ] && exe=".exe"
    # the compiler's own paths in the host's form (Windows' for the NDK's .exe under MSYS2)
    host_path() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s\n' "$1"; fi; }
fi
case "$arch" in
    x86_64)  asm=(--enable-x86asm --x86asmexe=nasm) ;;
    aarch64|arm64) asm=() ;;
    arm) asm=(--enable-neon) ;;
    *) echo "build_ffmpeg.sh: x86_64 and aarch64 only, not $arch" >&2; exit 1 ;;
esac

# FFmpeg's configure refuses these out-of-tree: said now, before dav1d is built.
case "$work" in
    *[[:blank:]]*) echo "build_ffmpeg.sh: the path has a space in it, which FFmpeg cannot build under: $work" >&2; exit 1 ;;
esac

rm -rf "$work" "$prefix"
mkdir -p "$work" "$prefix"

#-----------------------------------------------------------------------------
# dav1d: static, into libavcodec
#-----------------------------------------------------------------------------
tar -xf "$dav1d_tar" -C "$work"
dav1d_src="$(find "$work" -mindepth 1 -maxdepth 1 -type d -name 'dav1d-*' | head -1)"
cross=()
if [ "$platform" = android ]; then
    cat >"$work/android.cross" <<EOF
[binaries]
c = ['$(host_path "$tc/bin/clang$exe")', '--target=$triple$api']
ar = '$(host_path "$tc/bin/llvm-ar$exe")'
strip = '$(host_path "$tc/bin/llvm-strip$exe")'
[host_machine]
system = 'android'
cpu_family = '$meson_cpu'
cpu = '$meson_cpu'
endian = 'little'
EOF
    cross=(--cross-file "$work/android.cross")
fi
# A cross build's prefix must look absolute to the target (Android's "/"), which a Windows path
# does not: installed under "/" into a DESTDIR there, and its .pc pointed at where it went.
if [ "$platform" = ios ]; then
    cat >"$work/ios.cross" <<EOF
[binaries]
c = ['$ios_cc', '-target', '$triple', '-isysroot', '$sysroot']
ar = '$(xcrun -f ar)'
strip = '$(xcrun -f strip)'
[host_machine]
system = 'darwin'
cpu_family = '$arch'
cpu = '$arch'
endian = 'little'
EOF
    cross=(--cross-file "$work/ios.cross")
fi
meson_prefix="$prefix"; meson_env=()
# (MSYS2 would make Android's "/" its own root: that argument is kept as it is.
# Any other prefix has to be converted, or meson puts it under D:\d\...)
[ "$platform" = android ] && { meson_prefix=/; meson_env=(env MSYS2_ARG_CONV_EXCL=--prefix=); }
${meson_env[@]+"${meson_env[@]}"} meson setup "$work/dav1d-build" "$dav1d_src" ${cross[@]+"${cross[@]}"} \
    --prefix="$meson_prefix" --libdir=lib --buildtype=release --default-library=static \
    -Db_ndebug=true -Db_staticpic=true -Denable_tools=false -Denable_tests=false -Denable_examples=false
if [ "$platform" = android ]; then
    DESTDIR="$prefix" ninja -C "$work/dav1d-build" -j "$jobs" install
    sed -i "s|^prefix=.*|prefix=$prefix|" "$prefix/lib/pkgconfig/dav1d.pc"
else
    ninja -C "$work/dav1d-build" -j "$jobs" install
fi
export PKG_CONFIG_PATH="$prefix/lib/pkgconfig:${PKG_CONFIG_PATH:-}"

#-----------------------------------------------------------------------------
# FFmpeg
#-----------------------------------------------------------------------------
tar -xf "$ffmpeg_tar" -C "$work"
ffmpeg_src="$(find "$work" -mindepth 1 -maxdepth 1 -type d -name 'ffmpeg-*' | head -1)"

video="h264,hevc,vp9,av1,libdav1d,mpeg4,mpeg2video,mpeg1video,vc1,wmv1,wmv2,wmv3"
# wmav1/wmav2: a WMV's sound is nearly always WMA.
audio="aac,aac_latm,mp3float,mp3,mp2float,mp2,opus,vorbis,flac,ac3,eac3,wmav1,wmav2,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_f32le,pcm_u8,pcm_alaw,pcm_mulaw"
# mpegvideo, h264, hevc: not for files of those, but what an MPEG program stream's video is probed with.
demux="mov,matroska,avi,asf,mpegps,mpegts,m4v,mpegvideo,h264,hevc"
parse="h264,hevc,vp9,av1,mpeg4video,mpegvideo,vc1,aac,aac_latm,mpegaudio,opus,vorbis,flac,ac3"

hw_codecs="h264 hevc vp9 av1 mpeg2 vc1 wmv3"
hw=()
extra=()
if [ "$platform" = ios ]; then
    list=""
    for c in $hw_codecs; do
        case "$c" in vc1|wmv3) ;; *) list="$list,${c}_videotoolbox" ;; esac
    done
    hw=(--enable-videotoolbox --enable-hwaccel="${list#,}")
    extra=(--enable-pthreads --enable-pic --target-os=darwin --enable-cross-compile --cc="$ios_cc"
           --sysroot="$sysroot" --extra-cflags="-target $triple" --extra-ldflags="-target $triple"
           --install-name-dir=@rpath --pkg-config=pkg-config)
elif [ "$platform" = android ]; then
    # MediaCodec's decoders, picked over the software ones by the player (dil_ffmpeg.cpp), and
    # rendering into the ANativeWindow the hardware device names.
    video="$video,h264_mediacodec,hevc_mediacodec,vp9_mediacodec,av1_mediacodec,mpeg2_mediacodec,mpeg4_mediacodec"
    # (JNI is configure's condition; with no JavaVM set, the decoders use the NDK's codec)
    hw=(--enable-mediacodec --enable-jni)
    extra=(--enable-pthreads --enable-pic --target-os=android --enable-cross-compile --cpu="$cpu"
           --cc="$(host_path "$tc/bin/clang$exe")" --ar="$(host_path "$tc/bin/llvm-ar$exe")"
           --nm="$(host_path "$tc/bin/llvm-nm$exe")" --ranlib="$(host_path "$tc/bin/llvm-ranlib$exe")"
           --strip="$(host_path "$tc/bin/llvm-strip$exe")" --sysroot="$(host_path "$tc/sysroot")"
           --extra-cflags="--target=$triple$api"
           --extra-ldflags="--target=$triple$api -Wl,-z,max-page-size=16384"   # 16 KB page-size devices
           --pkg-config=pkg-config)
elif [ "$platform" = windows ]; then
    list=""
    for c in $hw_codecs; do list="$list,${c}_d3d11va,${c}_d3d11va2"; done
    hw=(--enable-d3d11va --enable-hwaccel="${list#,}")
    # libwinpthread statically: gcc's clock_gettime/nanosleep pull it in, and it
    # is not on a PC without MSYS2.
    extra=(--enable-w32threads --extra-ldflags=-static-libgcc --extra-libs=-l:libwinpthread.a --target-os=mingw64)
elif [ "$platform" = macos ]; then
    list=""
    for c in $hw_codecs; do
        case "$c" in vc1|wmv3) ;; *) list="$list,${c}_videotoolbox" ;; esac
    done
    # Named @rpath/...: the app's own folder (-rpath @executable_path) finds them.
    hw=(--enable-videotoolbox --enable-hwaccel="${list#,}")
    extra=(--enable-pthreads --enable-pic --install-name-dir=@rpath --extra-ldflags=-mmacosx-version-min=11.0
           --extra-cflags=-mmacosx-version-min=11.0)
else
    extra=(--enable-pthreads --enable-pic)
    if ! pkg-config --exists libva libva-drm libdrm; then
        echo "build_ffmpeg.sh: needs libva-dev and libdrm-dev for hardware decoding" >&2
        exit 1
    fi
    list=""
    for c in $hw_codecs; do list="$list,${c}_vaapi"; done
    # libdrm by name: --disable-autodetect turns it off, and VA-API frames reach the renderer through it.
    hw=(--enable-vaapi --enable-libdrm --enable-hwaccel="${list#,}")
fi

mkdir -p "$work/ffmpeg-build"
cd "$work/ffmpeg-build"
"$ffmpeg_src/configure" \
    --prefix="$prefix" --arch="$arch" \
    --enable-shared --disable-static --disable-programs --disable-doc \
    --disable-avdevice --disable-avfilter --disable-network --disable-debug \
    --disable-everything --disable-autodetect \
    --pkg-config-flags=--static \
    --enable-libdav1d --enable-protocol=file \
    --enable-decoder="$video,$audio" --enable-demuxer="$demux" --enable-parser="$parse" \
    "${asm[@]+"${asm[@]}"}" "${hw[@]}" "${extra[@]}"
make -j "$jobs"
make install

# What goes beside the program, under the names the loader opens: on Linux each
# library by its SONAME, and with them libva and libdrm, which FFmpeg's need just
# to load (so a machine without libva still plays, in software).
mkdir -p "$prefix/ship"
if [ "$platform" = windows ]; then
    cp "$prefix"/bin/*.dll "$prefix/ship/"
elif [ "$platform" = ios ]; then
    # each a framework: lib<name>.framework/lib<name>, its id and its references to the others
    # rewritten to @rpath/lib<name>.framework/lib<name>, and an Info.plist
    libs="avutil swresample swscale avcodec avformat"
    for lib in $libs; do
        dy="$(ls "$prefix/lib/lib$lib".*.dylib | grep -E "/lib$lib\.[0-9]+\.dylib\$" | head -1)"
        fw="$prefix/ship/lib$lib.framework"
        mkdir -p "$fw"
        cp -L "$dy" "$fw/lib$lib"
        install_name_tool -id "@rpath/lib$lib.framework/lib$lib" "$fw/lib$lib"
        for dep in $libs; do
            old="$(otool -L "$fw/lib$lib" | awk '{print $1}' | grep -E "^@rpath/lib$dep\.[0-9]+\.dylib\$" || true)"
            [ -z "$old" ] || install_name_tool -change "$old" "@rpath/lib$dep.framework/lib$dep" "$fw/lib$lib"
        done
        platforms=iPhoneOS; [ "$ios_sdk" = simulator ] && platforms=iPhoneSimulator
        cat >"$fw/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleExecutable</key><string>lib$lib</string>
	<key>CFBundleIdentifier</key><string>org.ffmpeg.lib$lib</string>
	<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
	<key>CFBundleName</key><string>lib$lib</string>
	<key>CFBundlePackageType</key><string>FMWK</string>
	<key>CFBundleShortVersionString</key><string>8.0.1</string>
	<key>CFBundleVersion</key><string>8.0.1</string>
	<key>CFBundleSupportedPlatforms</key><array><string>$platforms</string></array>
	<key>MinimumOSVersion</key><string>$ios_min</string>
</dict>
</plist>
EOF
    done
elif [ "$platform" = android ]; then
    # lib<name>.so, the SONAME too: what an APK's lib/<abi>/ holds and the loader opens
    for lib in avutil swresample swscale avcodec avformat; do
        cp -L "$prefix/lib/lib$lib.so" "$prefix/ship/"
    done
elif [ "$platform" = macos ]; then
    # Each by its install name, lib<name>.<major>.dylib.
    for lib in avutil swresample swscale avcodec avformat; do
        dy="$(ls "$prefix/lib/lib$lib".*.dylib | grep -E "/lib$lib\.[0-9]+\.dylib\$" | head -1)"
        cp -L "$dy" "$prefix/ship/"
    done
else
    for lib in avutil swresample swscale avcodec avformat; do
        so="$(ls "$prefix/lib/lib$lib".so.* | sort | head -1)"
        cp -L "$so" "$prefix/ship/"
    done
    va_dir="$(pkg-config --variable=libdir libva)"
    drm_dir="$(pkg-config --variable=libdir libdrm)"
    cp -L "$va_dir/libva.so.2" "$va_dir/libva-drm.so.2" "$drm_dir/libdrm.so.2" "$prefix/ship/"
fi

echo "built: $prefix"
