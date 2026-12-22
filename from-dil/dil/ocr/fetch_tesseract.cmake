# Fetching and building Tesseract and Leptonica for dil::ocr (dil_app OCR): Windows,
# Linux, the Mac, Android and iOS (the last three through the app's toolchain file,
# D92 stage 4).
#
# Neither is carried in the repo: the first configure of an app that says OCR
# downloads the two source releases pinned below (checked against their
# hashes), builds Leptonica -- with no image codecs, dil::ocr hands it pixels
# -- and then Tesseract against it, both static, with the app's own compiler,
# toolchain file and CRT, and installs them into
#
#     DIL_TESSERACT_DIR/<platform>-<compiler>/    include/, lib/
#
# (by default dil/third_party/tesseract, ignored by git). Later configures
# find the install and do nothing. The models (tessdata_fast) are fetched
# into DIL_TESSERACT_DIR/tessdata the same way.
#
# The first build takes a few minutes; its logs are kept under
# DIL_TESSERACT_DIR/build/<platform>-<compiler>/*.log.
#
# To move to other releases: change the versions and every hash together.
# Each hash is of the file as GitHub serves it (sha256sum).

set(DIL_TESSERACT_VERSION "5.5.3")
set(DIL_TESSERACT_SHA256  "9218e62793116d42a9f6d14cd9348518b27f382096eea3d0f2d1a24616bb5884")
set(DIL_LEPTONICA_VERSION "1.85.0")
set(DIL_LEPTONICA_SHA256  "3745ae3bf271a6801a2292eead83ac926e3a9bc1bf622e9cd4dd0f3786e17205")
# tessdata_fast at its 4.1.0 tag: the LSTM models, small and quick.
set(DIL_TESSDATA_TAG "4.1.0")
set(_dil_tessdata_hashes
    "eng=7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2"
    "por=c4932b937207a9514b7514d518b931a99938c02a28a5a5a553f8599ed58b7deb")

get_filename_component(_dil_tess_default "${CMAKE_CURRENT_LIST_DIR}/../third_party/tesseract" ABSOLUTE)
set(DIL_TESSERACT_DIR "${_dil_tess_default}" CACHE PATH
    "Where dil::ocr's Tesseract and Leptonica are built and installed, and its models fetched")

function(_dil_tess_download url file sha256)
    if(EXISTS "${file}")
        file(SHA256 "${file}" _have)
        if(_have STREQUAL "${sha256}")
            return()
        endif()
        file(REMOVE "${file}")
    endif()
    message(STATUS "DIL: OCR: downloading ${url}")
    file(DOWNLOAD "${url}" "${file}.part" EXPECTED_HASH SHA256=${sha256} STATUS _st TLS_VERIFY ON)
    list(GET _st 0 _code)
    if(NOT _code EQUAL 0)
        file(REMOVE "${file}.part")
        list(GET _st 1 _msg)
        message(FATAL_ERROR "DIL: OCR: could not download ${url}: ${_msg}")
    endif()
    file(RENAME "${file}.part" "${file}")
endfunction()

# Runs one step of the build, its output into <log>; a failure shows the tail.
function(_dil_tess_run log)
    execute_process(COMMAND ${ARGN} RESULT_VARIABLE _rc OUTPUT_FILE "${log}" ERROR_FILE "${log}.err")
    if(NOT _rc EQUAL 0)
        file(READ "${log}" _out)
        file(READ "${log}.err" _err)
        string(LENGTH "${_out}" _n)
        if(_n GREATER 6000)
            math(EXPR _from "${_n} - 6000")
            string(SUBSTRING "${_out}" ${_from} -1 _out)
        endif()
        message(FATAL_ERROR "DIL: OCR: a step of the Tesseract build failed (${_rc}):\n  ${ARGN}\n${_out}\n${_err}\n(log: ${log})")
    endif()
endfunction()

# dil_fetch_tesseract(<prefix_out> <libs_out>): the install's directory, and its
# static libraries (Tesseract's first) -- built first if they are not there.
function(dil_fetch_tesseract prefix_out libs_out)
    # A cross build (Android, iOS, the Mac's) goes through the app's own toolchain file, with
    # Tesseract's one try_run() (a TIFF check: no TIFF here) answered beforehand (D92 stage 4).
    set(_cross "")
    set(_tryrun -DLEPT_TIFF_RESULT=1 "-DLEPT_TIFF_RESULT__TRYRUN_OUTPUT=")
    if(ANDROID)
        set(_platform "android-${ANDROID_ABI}")
        set(_cross "-DCMAKE_TOOLCHAIN_FILE=${CMAKE_TOOLCHAIN_FILE}" "-DANDROID_ABI=${ANDROID_ABI}"
                   "-DANDROID_PLATFORM=${ANDROID_PLATFORM}" "-DANDROID_STL=${ANDROID_STL}" ${_tryrun})
    elseif(WIN32)
        set(_platform "win-x64")
    elseif(DIL_PLATFORM STREQUAL "ios")
        string(REPLACE ";" "-" _archs_name "${DIL_IOS_ARCHS}")
        set(_platform "ios-${DIL_IOS_SDK}-${_archs_name}")
        # (a list inside one argument: its semicolons escaped)
        string(REPLACE ";" "\\;" _archs_arg "${DIL_IOS_ARCHS}")
        set(_cross "-DCMAKE_TOOLCHAIN_FILE=${CMAKE_TOOLCHAIN_FILE}" "-DDIL_IOS_SDK=${DIL_IOS_SDK}"
                   "-DDIL_IOS_ARCHS=${_archs_arg}" ${_tryrun})
    elseif(APPLE)
        string(REPLACE ";" "-" _archs_name "${CMAKE_OSX_ARCHITECTURES}")
        if(NOT _archs_name)
            set(_archs_name "${CMAKE_SYSTEM_PROCESSOR}")
        endif()
        set(_platform "macos-${_archs_name}")
        string(REPLACE ";" "\\;" _archs_arg "${CMAKE_OSX_ARCHITECTURES}")
        set(_cross "-DCMAKE_TOOLCHAIN_FILE=${CMAKE_TOOLCHAIN_FILE}" "-DCMAKE_OSX_ARCHITECTURES=${_archs_arg}"
                   "-DCMAKE_OSX_DEPLOYMENT_TARGET=${CMAKE_OSX_DEPLOYMENT_TARGET}" ${_tryrun})
    elseif(CMAKE_SYSTEM_NAME STREQUAL "Linux")
        set(_platform "linux-${CMAKE_SYSTEM_PROCESSOR}")
    else()
        message(FATAL_ERROR "DIL: OCR: no Tesseract build for this platform")
    endif()
    set(_compiler "${DIL_TOOLCHAIN_COMPILER}")
    if(NOT _compiler)
        set(_compiler "${CMAKE_CXX_COMPILER_ID}")
    endif()
    set(_key "${_platform}-${_compiler}")
    get_filename_component(_root "${DIL_TESSERACT_DIR}" ABSOLUTE BASE_DIR "${CMAKE_SOURCE_DIR}")
    set(_prefix "${_root}/${_key}")
    # One configure at a time builds it (apps configured at once, on the working tree or an installed
    # DIL version's shared dil/); one that waited finds the stamp.
    file(MAKE_DIRECTORY "${_root}")
    file(LOCK "${_root}/${_key}.lock" GUARD FUNCTION TIMEOUT 7200)
    set(_stamp  "${_prefix}/dil-built.txt")
    set(_want   "tesseract ${DIL_TESSERACT_VERSION} leptonica ${DIL_LEPTONICA_VERSION}")

    set(_have "")
    if(EXISTS "${_stamp}")
        file(READ "${_stamp}" _have)
        string(STRIP "${_have}" _have)
    endif()
    if(NOT _have STREQUAL _want)
        file(REMOVE_RECURSE "${_prefix}")
        set(_dl    "${_root}/download")
        set(_src   "${_root}/src")
        set(_build "${_root}/build/${_key}")
        file(MAKE_DIRECTORY "${_dl}" "${_src}" "${_build}")

        set(_tess_tgz "${_dl}/tesseract-${DIL_TESSERACT_VERSION}.tar.gz")
        set(_lept_tgz "${_dl}/leptonica-${DIL_LEPTONICA_VERSION}.tar.gz")
        _dil_tess_download("https://github.com/tesseract-ocr/tesseract/archive/refs/tags/${DIL_TESSERACT_VERSION}.tar.gz"
                           "${_tess_tgz}" "${DIL_TESSERACT_SHA256}")
        _dil_tess_download("https://github.com/DanBloomberg/leptonica/releases/download/${DIL_LEPTONICA_VERSION}/leptonica-${DIL_LEPTONICA_VERSION}.tar.gz"
                           "${_lept_tgz}" "${DIL_LEPTONICA_SHA256}")
        set(_tess_src "${_src}/tesseract-${DIL_TESSERACT_VERSION}")
        set(_lept_src "${_src}/leptonica-${DIL_LEPTONICA_VERSION}")
        if(NOT EXISTS "${_tess_src}/CMakeLists.txt")
            file(ARCHIVE_EXTRACT INPUT "${_tess_tgz}" DESTINATION "${_src}")
        endif()
        if(NOT EXISTS "${_lept_src}/CMakeLists.txt")
            file(ARCHIVE_EXTRACT INPUT "${_lept_tgz}" DESTINATION "${_src}")
        endif()

        # The app's own compilers and CRT, named outright: not its toolchain
        # file, which wants variables (DIL_LLVM_BIN) Tesseract's own
        # try_compile projects do not pass on. Forward slashes: the sub-build
        # writes the paths into CMake code.
        set(_common -G "${CMAKE_GENERATOR}" -DCMAKE_BUILD_TYPE=Release "-DCMAKE_INSTALL_PREFIX=${_prefix}"
                    -DBUILD_SHARED_LIBS=OFF -DSW_BUILD=OFF
                    -DCMAKE_POLICY_DEFAULT_CMP0091=NEW -DCMAKE_POLICY_VERSION_MINIMUM=3.5
                    -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded)
        if(_cross)
            # the toolchain file names the compilers; the make program is the app's
            file(TO_CMAKE_PATH "${CMAKE_MAKE_PROGRAM}" _val)
            list(APPEND _common "-DCMAKE_MAKE_PROGRAM=${_val}" ${_cross})
        else()
            foreach(_v CMAKE_MAKE_PROGRAM CMAKE_C_COMPILER CMAKE_CXX_COMPILER CMAKE_AR CMAKE_LINKER
                       CMAKE_C_COMPILER_TARGET CMAKE_CXX_COMPILER_TARGET)
            # (Not CMAKE_SYSTEM_NAME: given, CMake calls it cross-compiling, and
            # Tesseract's try_run() refuses to run.)
                if(${_v})
                    file(TO_CMAKE_PATH "${${_v}}" _val)
                    list(APPEND _common "-D${_v}=${_val}")
                endif()
            endforeach()
        endif()

        message(STATUS "DIL: OCR: building Leptonica ${DIL_LEPTONICA_VERSION} (once; logs in ${_build})")
        _dil_tess_run("${_build}/leptonica-configure.log"
            "${CMAKE_COMMAND}" -S "${_lept_src}" -B "${_build}/leptonica" ${_common}
            -DBUILD_PROG=OFF -DENABLE_ZLIB=OFF -DENABLE_PNG=OFF -DENABLE_GIF=OFF -DENABLE_JPEG=OFF
            -DENABLE_TIFF=OFF -DENABLE_WEBP=OFF -DENABLE_OPENJPEG=OFF)
        _dil_tess_run("${_build}/leptonica-build.log"
            "${CMAKE_COMMAND}" --build "${_build}/leptonica" --target install)

        # Android: Tesseract asks for Google's cpu_features (its ndk_compat part), whose API is the
        # NDK's own sources/android/cpufeatures: that, built here as a static library, behind the
        # package config Tesseract looks for (D92 stage 4).
        set(_cpuf_cfg "")
        if(ANDROID)
            set(_cpuf "${_build}/cpufeatures")
            file(MAKE_DIRECTORY "${_cpuf}/src" "${_prefix}/include/ndk_compat" "${_prefix}/lib/cmake/CpuFeaturesNdkCompat")
            file(TO_CMAKE_PATH "${ANDROID_NDK}/sources/android/cpufeatures" _cpuf_src)
            file(WRITE "${_cpuf}/src/CMakeLists.txt"
                "cmake_minimum_required(VERSION 3.10)\nproject(dil_cpufeatures C)\n"
                "add_library(dil_cpufeatures STATIC \"${_cpuf_src}/cpu-features.c\")\n"
                "install(TARGETS dil_cpufeatures ARCHIVE DESTINATION lib)\n")
            _dil_tess_run("${_build}/cpufeatures-configure.log"
                "${CMAKE_COMMAND}" -S "${_cpuf}/src" -B "${_cpuf}/build" ${_common})
            _dil_tess_run("${_build}/cpufeatures-build.log"
                "${CMAKE_COMMAND}" --build "${_cpuf}/build" --target install)
            configure_file("${_cpuf_src}/cpu-features.h" "${_prefix}/include/ndk_compat/cpu-features.h" COPYONLY)
            file(WRITE "${_prefix}/lib/cmake/CpuFeaturesNdkCompat/CpuFeaturesNdkCompatConfig.cmake"
                "add_library(CpuFeatures::ndk_compat STATIC IMPORTED)\n"
                "set_target_properties(CpuFeatures::ndk_compat PROPERTIES IMPORTED_LOCATION \"${_prefix}/lib/libdil_cpufeatures.a\")\n")
            set(_cpuf_cfg "-DCpuFeaturesNdkCompat_DIR=${_prefix}/lib/cmake/CpuFeaturesNdkCompat")
        endif()

        message(STATUS "DIL: OCR: building Tesseract ${DIL_TESSERACT_VERSION} (once; a few minutes)")
        _dil_tess_run("${_build}/tesseract-configure.log"
            "${CMAKE_COMMAND}" -S "${_tess_src}" -B "${_build}/tesseract" ${_common}
            "-DLeptonica_DIR=${_prefix}/lib/cmake/leptonica" ${_cpuf_cfg}
            -DWIN32_MT_BUILD=ON -DBUILD_TRAINING_TOOLS=OFF -DBUILD_TESTS=OFF
            -DDISABLE_TIFF=ON -DDISABLE_ARCHIVE=ON -DDISABLE_CURL=ON -DGRAPHICS_DISABLED=ON
            -DDISABLED_LEGACY_ENGINE=ON -DOPENMP_BUILD=OFF -DENABLE_NATIVE=OFF
            -DENABLE_CCACHE=OFF -DINSTALL_CONFIGS=OFF -DUSE_SYSTEM_ICU=OFF)
        _dil_tess_run("${_build}/tesseract-build.log"
            "${CMAKE_COMMAND}" --build "${_build}/tesseract" --target install)

        file(WRITE "${_stamp}" "${_want}\n")
    endif()

    # The libraries, by what the two builds name them (tesseract55.lib,
    # leptonica-1.85.0.lib on Windows; libtesseract.a, libleptonica.a elsewhere).
    if(WIN32)
        file(GLOB _tess_lib "${_prefix}/lib/tesseract*.lib")
        file(GLOB _lept_lib "${_prefix}/lib/leptonica*.lib")
    else()
        file(GLOB _tess_lib "${_prefix}/lib/libtesseract*.a" "${_prefix}/lib64/libtesseract*.a")
        file(GLOB _lept_lib "${_prefix}/lib/libleptonica*.a" "${_prefix}/lib64/libleptonica*.a")
    endif()
    if(ANDROID)
        list(APPEND _lept_lib "${_prefix}/lib/libdil_cpufeatures.a")
    endif()
    if(NOT _tess_lib OR NOT _lept_lib)
        message(FATAL_ERROR "DIL: OCR: the Tesseract install in ${_prefix} has no libraries; delete it to rebuild")
    endif()
    set(${prefix_out} "${_prefix}" PARENT_SCOPE)
    set(${libs_out} ${_tess_lib} ${_lept_lib} PARENT_SCOPE)
endfunction()

# dil_fetch_tessdata(<dir_out> <files_out>): the models, fetched if missing.
function(dil_fetch_tessdata dir_out files_out)
    get_filename_component(_root "${DIL_TESSERACT_DIR}" ABSOLUTE BASE_DIR "${CMAKE_SOURCE_DIR}")
    set(_dir "${_root}/tessdata")
    file(MAKE_DIRECTORY "${_dir}")
    file(LOCK "${_root}/tessdata.lock" GUARD FUNCTION TIMEOUT 3600)   # one download at a time
    set(_files "")
    foreach(_pair IN LISTS _dil_tessdata_hashes)
        string(REPLACE "=" ";" _p "${_pair}")
        list(GET _p 0 _lang)
        list(GET _p 1 _sha)
        set(_f "${_dir}/${_lang}.traineddata")
        _dil_tess_download("https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/${DIL_TESSDATA_TAG}/${_lang}.traineddata"
                           "${_f}" "${_sha}")
        list(APPEND _files "${_f}")
    endforeach()
    set(${dir_out} "${_dir}" PARENT_SCOPE)
    set(${files_out} ${_files} PARENT_SCOPE)
endfunction()
