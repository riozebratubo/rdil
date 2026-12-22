# Tesseract and Leptonica for rdil-ocr, fetched with DIL's own script (from-dil/dil/ocr/
# fetch_tesseract.cmake, copied): the same pinned releases and hashes. build.rs runs it when
# something is missing:
#
#   cmake -DDIR=<dir> -P fetch.cmake
#       the two source releases, unpacked into <dir>/src, and the models into <dir>/tessdata;
#       rdil-ocr's build.rs builds them itself on Windows, Linux and the Mac
#   cmake -DDIR=<dir> -DABI=<abi> -DNDK=<ndk dir> -DAPI=<level> -P fetch.cmake
#       the same, then both built static with the NDK for one Android ABI, into
#       <dir>/android-<abi>-Clang, as a DIL app with OCR builds them (c++_static, with the
#       NDK's cpufeatures); Ninja from beside this cmake, or PATH's, or NINJA=<file>
cmake_minimum_required(VERSION 3.21)
if(NOT DIR)
    message(FATAL_ERROR "fetch.cmake: pass -DDIR=<the Tesseract folder>")
endif()
include("${CMAKE_CURRENT_LIST_DIR}/../../from-dil/dil/ocr/fetch_tesseract.cmake")
# (after the include, which gives its own default)
get_filename_component(DIL_TESSERACT_DIR "${DIR}" ABSOLUTE)
set(CMAKE_SOURCE_DIR "${DIL_TESSERACT_DIR}")

dil_fetch_tessdata(_tessdata _models)
message(STATUS "rdil-ocr: models in ${_tessdata}")

if(NOT ABI)
    file(MAKE_DIRECTORY "${DIL_TESSERACT_DIR}/download" "${DIL_TESSERACT_DIR}/src")
    file(LOCK "${DIL_TESSERACT_DIR}/src.lock" TIMEOUT 3600)
    set(_tess_tgz "${DIL_TESSERACT_DIR}/download/tesseract-${DIL_TESSERACT_VERSION}.tar.gz")
    set(_lept_tgz "${DIL_TESSERACT_DIR}/download/leptonica-${DIL_LEPTONICA_VERSION}.tar.gz")
    _dil_tess_download("https://github.com/tesseract-ocr/tesseract/archive/refs/tags/${DIL_TESSERACT_VERSION}.tar.gz"
                       "${_tess_tgz}" "${DIL_TESSERACT_SHA256}")
    _dil_tess_download("https://github.com/DanBloomberg/leptonica/releases/download/${DIL_LEPTONICA_VERSION}/leptonica-${DIL_LEPTONICA_VERSION}.tar.gz"
                       "${_lept_tgz}" "${DIL_LEPTONICA_SHA256}")
    if(NOT EXISTS "${DIL_TESSERACT_DIR}/src/tesseract-${DIL_TESSERACT_VERSION}/CMakeLists.txt")
        file(ARCHIVE_EXTRACT INPUT "${_tess_tgz}" DESTINATION "${DIL_TESSERACT_DIR}/src")
    endif()
    if(NOT EXISTS "${DIL_TESSERACT_DIR}/src/leptonica-${DIL_LEPTONICA_VERSION}/CMakeLists.txt")
        file(ARCHIVE_EXTRACT INPUT "${_lept_tgz}" DESTINATION "${DIL_TESSERACT_DIR}/src")
    endif()
    file(LOCK "${DIL_TESSERACT_DIR}/src.lock" RELEASE)
    message(STATUS "rdil-ocr: sources in ${DIL_TESSERACT_DIR}/src")
    return()
endif()

# Android: what fetch_tesseract.cmake reads from a DIL app's configure, given here.
if(NOT NDK OR NOT EXISTS "${NDK}/build/cmake/android.toolchain.cmake")
    message(FATAL_ERROR "fetch.cmake: -DNDK=<the Android NDK> (with build/cmake/android.toolchain.cmake) is needed for ABI ${ABI}")
endif()
if(NOT API)
    set(API 24)
endif()
if(NOT NINJA)
    get_filename_component(_cmake_bin "${CMAKE_COMMAND}" DIRECTORY)
    find_program(NINJA ninja HINTS "${_cmake_bin}")
endif()
if(NOT NINJA)
    message(FATAL_ERROR "fetch.cmake: no ninja (beside ${CMAKE_COMMAND}, or on PATH; or pass -DNINJA=<file>). The Android SDK's cmake has one.")
endif()
file(TO_CMAKE_PATH "${NDK}" ANDROID_NDK)
set(ANDROID TRUE)
set(ANDROID_ABI "${ABI}")
set(ANDROID_PLATFORM "android-${API}")
set(ANDROID_STL c++_static)
set(CMAKE_TOOLCHAIN_FILE "${ANDROID_NDK}/build/cmake/android.toolchain.cmake")
set(CMAKE_GENERATOR Ninja)
set(CMAKE_MAKE_PROGRAM "${NINJA}")
set(DIL_TOOLCHAIN_COMPILER Clang)
dil_fetch_tesseract(_prefix _libs)
message(STATUS "rdil-ocr: Tesseract for Android ${ABI} in ${_prefix}")
