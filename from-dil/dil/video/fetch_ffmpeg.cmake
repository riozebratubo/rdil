# Fetching and building FFmpeg (with dav1d inside it) for dil::video.
#
# Neither is carried in the repo: the first configure of an app that says VIDEO
# downloads the two source releases pinned below (checked against their hashes)
# and runs build_ffmpeg.sh once, installing into
#
#     DIL_FFMPEG_DIR/<platform>/    include/ bin/ lib/
#
# (by default dil/third_party/ffmpeg, ignored by git). Later configures find the
# install and do nothing. It can be built on its own:
#
#     cmake -P dil/video/fetch_ffmpeg.cmake
#
# Windows needs MSYS2 (DIL_MSYS2_DIR, C:/msys64 by default) with, in UCRT64: gcc,
# meson, ninja, nasm, pkgconf, and make and diffutils.
# Linux builds natively, for the machine it is on (x86_64 or aarch64), and needs
# gcc or clang, make, meson, ninja, pkg-config, libva-dev and libdrm-dev, and
# nasm on x86_64. Its libva and libdrm are installed beside FFmpeg's libraries.
#
# A change to build_ffmpeg.sh (the codec list, the flags) builds it again.
#
# To move to other releases: change the versions and both hashes together.

set(DIL_FFMPEG_VERSION "8.0.1")
set(DIL_FFMPEG_SHA256  "05ee0b03119b45c0bdb4df654b96802e909e0a752f72e4fe3794f487229e5a41")
set(DIL_DAV1D_VERSION  "1.5.1")
set(DIL_DAV1D_SHA256   "401813f1f89fa8fd4295805aa5284d9aed9bc7fc1fdbe554af4292f64cbabe21")

get_filename_component(_dil_ffmpeg_here "${CMAKE_CURRENT_LIST_DIR}" ABSOLUTE)
get_filename_component(_dil_ffmpeg_default "${_dil_ffmpeg_here}/../third_party/ffmpeg" ABSOLUTE)
if(NOT DEFINED DIL_FFMPEG_DIR)
    set(DIL_FFMPEG_DIR "${_dil_ffmpeg_default}")
endif()
if(NOT DEFINED DIL_MSYS2_DIR)
    set(DIL_MSYS2_DIR "C:/msys64")
endif()

function(_dil_ffmpeg_download url file sha256)
    if(EXISTS "${file}")
        file(SHA256 "${file}" _have)
        if(_have STREQUAL "${sha256}")
            return()
        endif()
        file(REMOVE "${file}")
    endif()
    message(STATUS "DIL: VIDEO: downloading ${url}")
    file(DOWNLOAD "${url}" "${file}.part" EXPECTED_HASH SHA256=${sha256} STATUS _st TLS_VERIFY ON)
    list(GET _st 0 _code)
    if(NOT _code EQUAL 0)
        file(REMOVE "${file}.part")
        list(GET _st 1 _msg)
        message(FATAL_ERROR "DIL: VIDEO: could not download ${url}: ${_msg}")
    endif()
    file(RENAME "${file}.part" "${file}")
endfunction()

# dil_fetch_ffmpeg(<prefix_out>): the install's directory, built first if it is
# not there.
function(dil_fetch_ffmpeg prefix_out)
    set(_android "")
    if(ANDROID)
        # Cross-compiled with the NDK this build uses (D92 stage 4), at the app's lowest API level.
        set(_platform "android-${ANDROID_ABI}")
        set(_android android "${ANDROID_ABI}" "${CMAKE_ANDROID_NDK}" "${ANDROID_PLATFORM_LEVEL}")
    elseif(DIL_PLATFORM STREQUAL "ios")
        # Xcode's clang for the device or the simulator, every architecture of the build (D92 stage 4).
        string(REPLACE ";" "-" _archs_name "${DIL_IOS_ARCHS}")
        string(REPLACE ";" " " _archs_words "${DIL_IOS_ARCHS}")
        set(_platform "ios-${DIL_IOS_SDK}-${_archs_name}")
        set(_android ios "${DIL_IOS_SDK}" "${_archs_words}" "${CMAKE_OSX_DEPLOYMENT_TARGET}")
    elseif(CMAKE_HOST_WIN32)
        set(_platform "win-x64")
    elseif(CMAKE_HOST_APPLE)
        execute_process(COMMAND uname -m OUTPUT_VARIABLE _arch OUTPUT_STRIP_TRAILING_WHITESPACE)
        set(_platform "macos-${_arch}")
    else()
        execute_process(COMMAND uname -m OUTPUT_VARIABLE _arch OUTPUT_STRIP_TRAILING_WHITESPACE)
        set(_platform "linux-${_arch}")
    endif()
    set(_root   "${DIL_FFMPEG_DIR}")
    set(_prefix "${_root}/${_platform}")
    # One configure at a time builds it (apps configured at once, on the working tree or an installed
    # DIL version's shared dil/); one that waited finds the stamp.
    file(MAKE_DIRECTORY "${_root}")
    file(LOCK "${_root}/${_platform}.lock" GUARD FUNCTION TIMEOUT 7200)
    set(_stamp  "${_root}/${_platform}.built.txt")
    file(SHA256 "${_dil_ffmpeg_here}/build_ffmpeg.sh" _script_hash)
    set(_want   "ffmpeg ${DIL_FFMPEG_VERSION} dav1d ${DIL_DAV1D_VERSION} script ${_script_hash}")

    set(_have "")
    if(EXISTS "${_stamp}")
        file(READ "${_stamp}" _have)
    endif()
    if(NOT _have STREQUAL _want)
        file(MAKE_DIRECTORY "${_root}/dl")
        set(_ff "${_root}/dl/ffmpeg-${DIL_FFMPEG_VERSION}.tar.xz")
        set(_d1 "${_root}/dl/dav1d-${DIL_DAV1D_VERSION}.tar.xz")
        _dil_ffmpeg_download("https://ffmpeg.org/releases/ffmpeg-${DIL_FFMPEG_VERSION}.tar.xz" "${_ff}" "${DIL_FFMPEG_SHA256}")
        _dil_ffmpeg_download("https://downloads.videolan.org/pub/videolan/dav1d/${DIL_DAV1D_VERSION}/dav1d-${DIL_DAV1D_VERSION}.tar.xz"
                             "${_d1}" "${DIL_DAV1D_SHA256}")

        set(_work "${_root}/build-${_platform}")
        set(_log  "${_root}/${_platform}.log")
        message(STATUS "DIL: VIDEO: building FFmpeg (once; several minutes; log: ${_log})")
        if(CMAKE_HOST_WIN32)
            if(NOT EXISTS "${DIL_MSYS2_DIR}/usr/bin/bash.exe")
                message(FATAL_ERROR "DIL: VIDEO: MSYS2 not found at ${DIL_MSYS2_DIR} (set DIL_MSYS2_DIR)")
            endif()
            # A login shell, for UCRT64's PATH. The paths go by the environment,
            # so no character in them can break the quoting of the command.
            # An app's configure runs inside Visual Studio's environment
            # (build-windows.ps1 calls vcvars64): left to itself, meson then
            # picks VS's cl/clang-cl over UCRT64's gcc and fails looking for
            # lld-link. So gcc is named, MSYS2 keeps its own minimal PATH, and
            # VS's compiler and linker settings are dropped.
            set(_cmd "${CMAKE_COMMAND}" -E env
                     --unset=LD --unset=CFLAGS --unset=CXXFLAGS --unset=LDFLAGS --unset=CPPFLAGS
                     --unset=INCLUDE --unset=LIB --unset=LIBPATH --unset=VSINSTALLDIR --unset=VCINSTALLDIR
                     CC=gcc CXX=g++ AR=ar MSYS2_PATH_TYPE=minimal
                     MSYSTEM=UCRT64 CHERE_INVOKING=1
                     "DIL_FF_SCRIPT=${_dil_ffmpeg_here}/build_ffmpeg.sh" "DIL_FF_TAR=${_ff}" "DIL_D1_TAR=${_d1}"
                     "DIL_FF_PREFIX=${_prefix}" "DIL_FF_WORK=${_work}" "DIL_FF_ANDROID=${_android}"
                     "${DIL_MSYS2_DIR}/usr/bin/bash.exe" -lc
                     "bash \"$(cygpath -u \"$DIL_FF_SCRIPT\")\" \"$DIL_FF_TAR\" \"$DIL_D1_TAR\" \"$DIL_FF_PREFIX\" \"$DIL_FF_WORK\" $(printf '%s' \"$DIL_FF_ANDROID\" | tr '\;' ' ')")
        else()
            set(_cmd bash "${_dil_ffmpeg_here}/build_ffmpeg.sh" "${_ff}" "${_d1}" "${_prefix}" "${_work}" ${_android})
        endif()
        execute_process(COMMAND ${_cmd} RESULT_VARIABLE _rc OUTPUT_FILE "${_log}" ERROR_FILE "${_log}.err")
        if(NOT _rc EQUAL 0)
            file(READ "${_log}.err" _err)
            message(FATAL_ERROR "DIL: VIDEO: the FFmpeg build failed (${_rc}):\n${_err}\n(log: ${_log})")
        endif()
        file(WRITE "${_stamp}" "${_want}")
    endif()
    set(${prefix_out} "${_prefix}" PARENT_SCOPE)
endfunction()

# cmake -P: just build it.
if(CMAKE_SCRIPT_MODE_FILE AND CMAKE_SCRIPT_MODE_FILE STREQUAL CMAKE_CURRENT_LIST_FILE)
    dil_fetch_ffmpeg(_prefix)
    message(STATUS "DIL: VIDEO: FFmpeg is in ${_prefix}")
endif()
