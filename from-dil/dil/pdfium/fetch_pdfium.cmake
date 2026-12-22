# Fetching PDFium's prebuilt binaries (bblanchon/pdfium-binaries
# Q3), one platform archive at a time.
#
# Each archive is ~3-4 MB (the non-V8/XFA build: no JavaScript, no forms --
# An app reads and renders, it does not run scripted PDFs) and DIL does not
# carry any of them: whichever platform is actually being built for is
# downloaded, once, at configure time, into DIL_PDFIUM_DIR/<platform>/, and
# checked against the hash pinned below. A project that keeps its own copy --
# the same layout the archive unpacks to, in a directory of its choosing --
# is never fetched for.
#
# Two ways in:
#
#   include(<this file>)  then  dil_fetch_pdfium(<dir> <platform>)   from a CMakeLists
#   cmake -DDIR=<dir> -DPLATFORM=<platform> -P <this file>            from a script
#
# <platform> is one of: android-arm64, android-arm, android-x64, win-x64, linux-x64, linux-arm64, mac-univ,
# ios-device-arm64, ios-simulator-arm64, ios-simulator-x64 (a dylib: iOS takes it as an embedded framework) --
# dil_pdfium.cmake maps ANDROID_ABI / the host onto these.
#
# To move to another release: change DIL_PDFIUM_TAG and every hash together
# (chromium/8066 is what was current 2026-09-22; bblanchon publishes a fresh
# tag roughly monthly). Each hash is of the .tgz as GitHub serves it.

set(DIL_PDFIUM_TAG "chromium/8066")

set(_dil_pdfium_hashes
    "android-arm64=a665e3a9d40fb0024e3959261a400a722a13f7aa6602c59a82c93d44a362c055"
    "android-arm=0812590de0a652f3c6620263316374a97134d8c0157ad1867005e53cf87e30c5"
    "android-x64=44b9444d58f055ab892019aea27423bab74d671a37b5bad84647a91abec82a1d"
    "win-x64=739a57d597d864297909cc40a2411eba728490c76a0fa25e3ea299c7f6b07020"
    "linux-x64=0b43f405477cf2cfc4dbff06905093c3309756c6bca1fb9da99234a2ca97fed2"
    "linux-arm64=0e6f90dccbc6b81fd5d7106abaf164c4222178f024c204d00d526b60fd2ad535"
    "mac-univ=a09650f24f0ed792fffa42324865ff25974cf16a287b0a2a17dd973d03a9eb77"
    "ios-device-arm64=0b4c5e0a6a4e9e6102ca832b704a676b1bbd5fb7ae7ba23caeb91bbca305a952"
    "ios-simulator-arm64=db5b87b7137e52a7e9c11eb8cf9b0f921144fb915c802c4a4e37443e6a084f9d"
    "ios-simulator-x64=748649d63cc145d970f0087c401d243d867e8a2c8e4558ae56ff7f8f0ff44e29")

function(_dil_pdfium_hash platform out_var)
    foreach(_pair IN LISTS _dil_pdfium_hashes)
        if(_pair MATCHES "^${platform}=(.+)$")
            set(${out_var} "${CMAKE_MATCH_1}" PARENT_SCOPE)
            return()
        endif()
    endforeach()
    message(FATAL_ERROR
        "DIL: no PDFium hash pinned for platform '${platform}' -- "
        "known platforms: android-arm64, android-arm, android-x64, win-x64, linux-x64, linux-arm64, mac-univ, "
        "ios-device-arm64, ios-simulator-arm64, ios-simulator-x64")
endfunction()

# What a fetch of <platform> leaves behind, so callers can tell a complete
# directory from a half-finished one without re-deriving the file list.
function(_dil_pdfium_marker platform out_var)
    if(platform STREQUAL "win-x64")
        set(${out_var} "bin/pdfium.dll" PARENT_SCOPE)
    elseif(platform MATCHES "^(mac|ios)-")
        set(${out_var} "lib/libpdfium.dylib" PARENT_SCOPE)
    else()
        set(${out_var} "lib/libpdfium.so" PARENT_SCOPE)
    endif()
endfunction()

function(dil_fetch_pdfium dir platform)
    # One fetch at a time (configures at once); one that waited finds it fetched.
    get_filename_component(_parent "${dir}" DIRECTORY)
    file(MAKE_DIRECTORY "${_parent}")
    file(LOCK "${dir}.lock" GUARD FUNCTION TIMEOUT 3600)
    _dil_pdfium_marker("${platform}" _marker)
    if(EXISTS "${dir}/${_marker}" AND EXISTS "${dir}/include/fpdfview.h")
        return()
    endif()

    _dil_pdfium_hash("${platform}" _sha256)

    file(MAKE_DIRECTORY "${dir}")
    set(_archive "${dir}/pdfium-${platform}.tgz")
    set(_tmp     "${dir}/unpack")

    # %-encoded slash: the tag itself is "chromium/8066", and GitHub's release
    # download URL wants that literally as the path segment, not a second path
    # level.
    string(REPLACE "/" "%2F" _tag_enc "${DIL_PDFIUM_TAG}")
    set(_url "https://github.com/bblanchon/pdfium-binaries/releases/download/${_tag_enc}/pdfium-${platform}.tgz")

    message(STATUS "DIL: fetching PDFium (${platform}, ${DIL_PDFIUM_TAG}) into ${dir}")
    file(DOWNLOAD "${_url}" "${_archive}"
         EXPECTED_HASH "SHA256=${_sha256}"
         TLS_VERIFY ON
         STATUS _status)
    list(GET _status 0 _code)
    if(NOT _code EQUAL 0)
        list(GET _status 1 _why)
        file(REMOVE "${_archive}")
        message(FATAL_ERROR
            "DIL: could not fetch PDFium (${_why}).\n"
            "  ${_url}\n"
            "Download it by hand and unpack it into\n"
            "  ${dir}\n"
            "or point DIL_PDFIUM_DIR at a directory that already has that layout.")
    endif()

    file(REMOVE_RECURSE "${_tmp}")
    file(MAKE_DIRECTORY "${_tmp}")
    file(ARCHIVE_EXTRACT INPUT "${_archive}" DESTINATION "${_tmp}")

    # The archive's own layout (LICENSE, VERSION, include/, lib/, bin/ for
    # win-x64) unpacks flat, so it is simply moved into place.
    file(GLOB _entries "${_tmp}/*")
    foreach(_entry IN LISTS _entries)
        file(COPY "${_entry}" DESTINATION "${dir}")
    endforeach()

    file(REMOVE_RECURSE "${_tmp}")
    file(REMOVE "${_archive}")

    if(NOT EXISTS "${dir}/${_marker}")
        message(FATAL_ERROR "DIL: the PDFium download for ${platform} has no ${_marker} in it")
    endif()
endfunction()

# Run as a script: cmake -DDIR=<dir> -DPLATFORM=<platform> -P fetch_pdfium.cmake
if(CMAKE_SCRIPT_MODE_FILE AND DIR AND PLATFORM)
    dil_fetch_pdfium("${DIR}" "${PLATFORM}")
endif()
