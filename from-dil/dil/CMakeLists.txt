#
# DIL build glue.
#
# include() this from the app's CMakeLists (not add_subdirectory -- it defines
# a function the caller needs). It does two things:
#
#   1. Builds dilc for the HOST as a nested CMake project, wired in as a real
#      dependency: edit dil/compiler/*.cpp and the next build rebuilds dilc,
#      re-runs codegen, and relinks the app.
#   2. Defines dil_add_ui(<target> <file.dil>...) which adds the generated
#      sources and the device runtime to that target, and
#      dil_add_preview(<file.dil>...) which builds the desktop preview for the
#      same files -- a second host project, not part of the app's build.
#
# The awkward part is that the app is cross-compiled to Android, so the nested
# build must not inherit that toolchain -- and the Android SDK's CMake is 3.22,
# which predates Visual Studio 18 and does not know its generator. Visual Studio
# ships its own, newer CMake; that is what gets used for the host build.
#
# This file also stands on its own: `cmake -S dil -B <dir>` configures it
# directly (no app, no include()) as an otherwise-empty project whose only
# real job is the dilc build below. That is for tooling with no app of its own
# to build dilc for it (dil/test/proof's harness-selftest.ps1): it builds dilc
# here instead of just failing when the shared location from an app build is
# not there yet. An app's own include() still runs this exact same file, and
# CMAKE_SOURCE_DIR is the app's by then, so this block never fires for it.
if(CMAKE_CURRENT_LIST_DIR STREQUAL CMAKE_SOURCE_DIR)
    cmake_minimum_required(VERSION 3.22)
    project(dil_framework NONE)
endif()

include(ExternalProject)
include(CMakeParseArguments)

get_filename_component(DIL_ROOT         "${CMAKE_CURRENT_LIST_DIR}" ABSOLUTE)
get_filename_component(DIL_INCLUDE_ROOT "${DIL_ROOT}/.." ABSOLUTE)

# ---------------------------------------------------------------------------
# Size-first codegen
# ---------------------------------------------------------------------------
#
# What every DIL app is built with, and what dil_support inherits from it.
#
#   -Oz                      clang minimum-size (beats -Os)
#   -fno-exceptions/-rtti    our code neither throws nor needs typeinfo, so no
#                            unwind tables are emitted for any of it. libc++ is
#                            prebuilt with exceptions and brings its own; see
#                            dil/README.md for what that came to.
#   -fno-threadsafe-statics  removes __cxa_guard_* calls. A function-local
#                            static is then NOT safe to reach first from two
#                            threads: anything a worker (dil::net, the picture
#                            decoders, JNI) may reach first lives at namespace
#                            scope instead
#   -fstack-protector-strong a canary in functions with arrays or taken
#                            addresses: DIL parses pictures, archives, HTML,
#                            XML and JSON it did not make, and an overflow in
#                            one should abort rather than run on
#   -f*-sections + --gc-sections + --icf=all   drop and fold what is unreached
#   -flto                    whole-program; combined with the version script
#                            below the linker can internalise nearly everything
#
# DIL_SIZE_FLAGS_C is the same list without the C++-only entries, for the NDK's
# native_app_glue.
set(DIL_SIZE_FLAGS
    -Oz
    -flto=full
    -fno-exceptions
    -fno-rtti
    -fno-unwind-tables
    -fno-asynchronous-unwind-tables
    -fstack-protector-strong
    -fno-threadsafe-statics
    -fomit-frame-pointer
    -fmerge-all-constants
    -fno-unique-section-names
    -ffunction-sections
    -fdata-sections
    -fvisibility=hidden
    -fvisibility-inlines-hidden)

# (dil/cmake/dil_windows.cmake replaces both for a Windows build.)
set(DIL_SIZE_FLAGS_C
    -Oz -flto=full -fstack-protector-strong -fomit-frame-pointer
    -ffunction-sections -fdata-sections -fvisibility=hidden)

# The debug build (`build.ps1 -Debug`, `build.sh --debug`):
# -O0 with full debug info, no LTO, frame pointers and unwind tables kept so a
# debugger can walk the stack; dilc puts a #line on every DIL statement
# (--debug-lines) and writes the .dilmap; DIL_DEBUG_BUILD compiles in the
# wait-for-debugger hook (dil/app/dil_debug_wait.h). The language rules stay
# those of a release build (no exceptions, no RTTI), so the code is the same
# code. Release builds are untouched.
option(DIL_DEBUG "Build a debuggable app: -O0 -g, dilc --debug-lines" OFF)
option(DIL_SPEED_HOT "Android: build the frame's hottest DIL files with -O2 (see dil_add_ui)" ON)
if(DIL_DEBUG)
    set(DIL_SIZE_FLAGS
        -O0 -g -fstandalone-debug
        -fno-exceptions -fno-rtti
        -fno-threadsafe-statics
        -fstack-protector-strong
        -fno-omit-frame-pointer
        -ffunction-sections -fdata-sections
        -fvisibility=hidden -fvisibility-inlines-hidden
        -DDIL_DEBUG_BUILD=1)
    set(DIL_SIZE_FLAGS_C
        -O0 -g -fstandalone-debug -fstack-protector-strong -fno-omit-frame-pointer
        -ffunction-sections -fdata-sections -fvisibility=hidden -DDIL_DEBUG_BUILD=1)
    set(DIL_DILC_DEBUG_ARGS --debug-lines)
    # The live inspector: the reflection tables (DIL_HOOKS) and
    # the server DILdbg talks to (dil/debug/dil_inspect.cpp), in every target of
    # a debug build -- dil_support and the screens agree on Component's layout.
    add_compile_definitions(DIL_INSPECT=1)
else()
    set(DIL_DILC_DEBUG_ARGS "")
endif()

# dil_add_sql(): SQLite and its wrapper, for the apps that say SQL. Not part of
# dil_support -- see dil/sql/dil_sql.cmake.
include("${DIL_ROOT}/sql/dil_sql.cmake")

# dil_add_regex(): the regular-expression parser and interpreter, for the apps
# that say REGEX -- what RegExp() needs to take a pattern made while running. A
# pattern written out is compiled by dilc into C++ and needs neither.
# UNICODE adds Unicode's property tables (REGEX_UNICODE): \p{...} in a pattern
# made while running. dilc carries them for the patterns written out.
function(dil_add_regex target)
    target_sources(${target} PRIVATE
        "${DIL_ROOT}/runtime/dil_regex_parse.cpp"
        "${DIL_ROOT}/runtime/dil_regex_run.cpp")
    if("UNICODE" IN_LIST ARGN)
        target_sources(${target} PRIVATE "${DIL_ROOT}/runtime/dil_regex_props.cpp")
    endif()
endfunction()

# dil_add_pdfium() / dil_add_pdfium_preview(): PDFium's prebuilt binaries, for
# the apps that say PDFIUM. Not part of dil_support -- see
# dil/pdfium/dil_pdfium.cmake.
include("${DIL_ROOT}/pdfium/dil_pdfium.cmake")

# dil_add_test(): DIL Test's C++ test programs. Only functions; an
# app that calls none builds none of it. Under this (Android) toolchain the
# program is built for the phone and not registered with ctest.
include("${DIL_ROOT}/test/dil_test.cmake")

# ---------------------------------------------------------------------------
# Find a CMake that can drive a host build
# ---------------------------------------------------------------------------

if(NOT DIL_HOST_CMAKE)
    set(_vswhere "$ENV{ProgramFiles\(x86\)}/Microsoft Visual Studio/Installer/vswhere.exe")
    if(EXISTS "${_vswhere}")
        execute_process(
            COMMAND "${_vswhere}" -latest -products * -property installationPath
            OUTPUT_VARIABLE  _vs_path
            OUTPUT_STRIP_TRAILING_WHITESPACE
            ERROR_QUIET)
        set(_vs_cmake
            "${_vs_path}/Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin/cmake.exe")
        if(_vs_path AND EXISTS "${_vs_cmake}")
            set(DIL_HOST_CMAKE "${_vs_cmake}")
        endif()
    endif()
endif()

if(NOT DIL_HOST_CMAKE)
    # No Visual Studio found. The CMake running right now is the only option;
    # it will work if it knows a usable host generator.
    set(DIL_HOST_CMAKE "${CMAKE_COMMAND}")
endif()

# Ask that CMake which generator it defaults to. The default is marked with a
# '*' in --help output, and on Windows it is the newest installed Visual Studio,
# which is exactly what is wanted here.
if(NOT DIL_HOST_GENERATOR)
    execute_process(
        COMMAND "${DIL_HOST_CMAKE}" --help
        OUTPUT_VARIABLE _help
        ERROR_QUIET)
    # The default generator is the one marked with '*'. [*] rather than \* so
    # there is no question about how CMake's regex engine reads the escape.
    string(REGEX MATCH "[*] (Visual Studio [0-9]+ [0-9]+)" _m "${_help}")
    if(CMAKE_MATCH_1)
        set(DIL_HOST_GENERATOR "${CMAKE_MATCH_1}")
    endif()
endif()

# Linux and macOS hosts: Ninja (build.sh puts one on PATH or uses the SDK's).
if(NOT DIL_HOST_GENERATOR AND NOT CMAKE_HOST_WIN32)
    find_program(_dil_host_ninja ninja HINTS "${CMAKE_MAKE_PROGRAM}")
    if(_dil_host_ninja OR CMAKE_MAKE_PROGRAM MATCHES "ninja")
        set(DIL_HOST_GENERATOR "Ninja")
    else()
        set(DIL_HOST_GENERATOR "Unix Makefiles")
    endif()
endif()

if(NOT DIL_HOST_GENERATOR)
    message(FATAL_ERROR
        "DIL: could not work out a host generator for building dilc.\n"
        "Pass one explicitly, for example:\n"
        "  -DDIL_HOST_CMAKE=\"C:/Program Files/CMake/bin/cmake.exe\"\n"
        "  -DDIL_HOST_GENERATOR=\"Visual Studio 18 2026\"")
endif()

message(STATUS "DIL host cmake     ${DIL_HOST_CMAKE}")
message(STATUS "DIL host generator ${DIL_HOST_GENERATOR}")

# ---------------------------------------------------------------------------
# Build dilc for the host
# ---------------------------------------------------------------------------
#
# dilc takes no app-specific input (unlike dil_preview_host below, which bakes
# in an app's own .dil files, namespace and theme) -- it is the same binary
# for every app built from the same dil/compiler sources. Each app used to
# build its own copy under its own CMAKE_BINARY_DIR (build\<abi>-<app>\dilc-host),
# which meant recompiling and re-linking the identical compiler from scratch
# for every app, in as many separate copies as there are apps. It is built
# here instead, once, at a location fixed relative to this file rather than to
# the including app's build directory, so every app that includes this file
# shares the one binary. This assumes apps are built one at a time -- two
# builds racing on this directory at once is not guarded against.
get_filename_component(DIL_REPO_ROOT "${DIL_ROOT}/.." ABSOLUTE)
set(DIL_HOST_DIR "${DIL_REPO_ROOT}/build/dilc")

# CMAKE_EXECUTABLE_SUFFIX is the *target's* suffix, which is empty under the
# Android toolchain. dilc is a host binary, so what matters is the host OS.
if(CMAKE_HOST_WIN32)
    set(DILC_EXE "${DIL_HOST_DIR}/bin/dilc.exe")
else()
    set(DILC_EXE "${DIL_HOST_DIR}/bin/dilc")
endif()

# Why there is no install step, and why DILC_EXE is both this step's byproduct
# and a file dependency of codegen in dil_add_ui():
#
# BUILD_ALWAYS re-runs the build step every time, but Ninja marks steps that
# have byproducts `restat`: after a step runs, anything downstream of an output
# whose timestamp did not move is skipped. An install step hanging off the build
# step was skipped that way -- which once left a stale v1 dilc in install/bin
# while the freshly built one sat unused in build/Release.
#
# So dilc links straight to DILC_EXE (DILC_OUTPUT_DIR, no per-config
# subdirectory) and is declared the build step's byproduct. restat then works in
# our favour: when MSBuild really relinks dilc, codegen re-runs; when dilc is
# unchanged, nothing downstream does.
#
# Clearing CMAKE_TOOLCHAIN_FILE is what makes this a host build rather than a
# second Android one.
#
# DIL_PREBUILT_DILC=ON skips that build and uses the DILC_EXE already there:
# tests\dil-test.ps1 builds dilc once and then configures its suites this way,
# so suites building at the same time neither race on build\dilc nor relink a
# dilc.exe another suite is running. dilc_host stays a target (an empty one),
# so everything that depends on it still configures.
option(DIL_PREBUILT_DILC "Use the dilc already at build/dilc instead of building it" OFF)
if(DIL_PREBUILT_DILC)
    if(NOT EXISTS "${DILC_EXE}")
        message(FATAL_ERROR "DIL_PREBUILT_DILC is ON but there is no dilc at ${DILC_EXE}")
    endif()
    add_custom_target(dilc_host)
else()
# CMAKE_BUILD_TYPE only for a single-config generator: Visual Studio's (the
# Windows host's) ignores it, and CMake warned on every cold build that the
# variable was "not used by the project". --config Release picks the config there.
set(_dil_host_build_type -DCMAKE_BUILD_TYPE=Release)
if(DIL_HOST_GENERATOR MATCHES "^(Visual Studio|Xcode|Ninja Multi-Config)")
    set(_dil_host_build_type "")
endif()
ExternalProject_Add(dilc_host
    SOURCE_DIR       "${DIL_ROOT}/compiler"
    PREFIX           "${DIL_HOST_DIR}"
    BINARY_DIR       "${DIL_HOST_DIR}/build"
    CMAKE_COMMAND    "${DIL_HOST_CMAKE}"
    CMAKE_GENERATOR  "${DIL_HOST_GENERATOR}"
    CMAKE_ARGS       -DCMAKE_TOOLCHAIN_FILE=
                     ${_dil_host_build_type}
                     -DDILC_OUTPUT_DIR=${DIL_HOST_DIR}/bin
    BUILD_COMMAND    "${DIL_HOST_CMAKE}" --build <BINARY_DIR> --config Release
    INSTALL_COMMAND  ""
    BUILD_BYPRODUCTS "${DILC_EXE}"
    BUILD_ALWAYS     1
    USES_TERMINAL_BUILD 1)
endif()

# ---------------------------------------------------------------------------
# dil_support - the device-side DIL library
# ---------------------------------------------------------------------------
#
# The layout runtime, plus the per-platform glue a host has to supply: on
# Android that means system-bar and display-cutout insets, which have no NDK
# entry point and so are fetched over JNI. On a desktop host -- the preview --
# the same facts are simulated for the device being shown (dil_desktop.h).
#
# This is device code. It is cross-compiled with the app and cannot be part of
# dilc, which is a host executable -- one is arm64 Android, the other is x64
# Windows. What they share is this file: dil/CMakeLists.txt builds both and
# hands both to the app build.
#
# fxc over dil/render/dil_d3d11.hlsl, one header per entry point (a byte array
# named after it), in <build>/gen/d3d11. <out_dir> gets that directory.
function(_dil_d3d11_shaders out_dir)
    if(NOT TARGET dil_d3d11_shaders)
        find_program(DIL_FXC fxc
            HINTS "$ENV{WindowsSdkVerBinPath}/x64" "$ENV{WindowsSdkBinPath}/x64"
                  "$ENV{ProgramFiles\(x86\)}/Windows Kits/10/bin/10.0.26100.0/x64"
                  "$ENV{ProgramFiles\(x86\)}/Windows Kits/10/bin/10.0.22621.0/x64")
        if(NOT DIL_FXC)
            message(FATAL_ERROR "DIL: fxc.exe (the Windows SDK's shader compiler) was not found; "
                                "build.ps1 -Platform windows runs CMake in the Visual Studio environment")
        endif()
        set(_dir "${CMAKE_BINARY_DIR}/gen/d3d11")
        file(MAKE_DIRECTORY "${_dir}")
        set(_hlsl "${DIL_ROOT}/render/dil_d3d11.hlsl")
        set(_outs "")
        foreach(_e "vs_main:vs_4_0:kVsMain" "ps_main:ps_4_0:kPsMain" "ps_blur:ps_4_0:kPsBlur"
                   "ps_shadow:ps_4_0:kPsShadow"
                   # The graphics work's shader variants: included only by the feature's own .cpp.
                   "ps_gradient:ps_4_0:kPsGradient" "ps_roundclip:ps_4_0:kPsRoundClip" "ps_blendshader:ps_4_0:kPsBlendShader"
                   "ps_colormatrix:ps_4_0:kPsColorMatrix" "ps_opacitymask:ps_4_0:kPsOpacityMask"
                   "ps_innershadow:ps_4_0:kPsInnerShadow" "ps_pattern:ps_4_0:kPsPattern"
                   "ps_boxshadow:ps_4_0:kPsBoxShadow" "ps_sdftext:ps_4_0:kPsSdfText"
                   "ps_lcdtext:ps_4_0:kPsLcdText")
            string(REPLACE ":" ";" _p "${_e}")
            list(GET _p 0 _entry)
            list(GET _p 1 _profile)
            list(GET _p 2 _var)
            add_custom_command(
                OUTPUT  "${_dir}/${_var}.h"
                COMMAND "${DIL_FXC}" /nologo /T ${_profile} /E ${_entry} /O3 /Vn ${_var} /Fh "${_dir}/${_var}.h" "${_hlsl}"
                DEPENDS "${_hlsl}"
                COMMENT "fxc ${_entry}"
                VERBATIM)
            list(APPEND _outs "${_dir}/${_var}.h")
        endforeach()
        add_custom_target(dil_d3d11_shaders DEPENDS ${_outs})
        set_source_files_properties("${DIL_ROOT}/render/dil_d3d11.cpp" "${DIL_ROOT}/render/dil_gradient.cpp"
                                    "${DIL_ROOT}/render/dil_layer_fx.cpp" "${DIL_ROOT}/render/dil_box_shadow.cpp"
                                    "${DIL_ROOT}/render/dil_text_sdf.cpp" "${DIL_ROOT}/render/dil_font_dwrite.cpp"
                                    PROPERTIES OBJECT_DEPENDS "${_outs}")
        set(DIL_D3D11_DIR "${_dir}" CACHE INTERNAL "")
    endif()
    set(${out_dir} "${DIL_D3D11_DIR}" PARENT_SCOPE)
endfunction()

function(_dil_define_support consumer)
    # The opt-in text features the app asked for (dil_text.cmake).
    dil_text_sources("${DIL_ROOT}" _text_srcs _text_support _text_defs _text_inc)
    # ...and audio (dil_audio.cmake).
    dil_audio_sources("${DIL_ROOT}" _audio_srcs _audio_defs _audio_libs)
    # ...and links and shares into the app (dil_inbound.cmake).
    dil_inbound_sources("${DIL_ROOT}" _inbound_srcs _inbound_defs)
    # ...and starting programs, on a desktop that asked (dil_process.cmake).
    dil_process_sources("${DIL_ROOT}" _process_srcs)
    # ...and the photo and video library (dil_media.cmake).
    dil_media_sources("${DIL_ROOT}" _media_srcs _media_libs)
    # ...and the system tray (dil_tray.cmake).
    dil_tray_sources("${DIL_ROOT}" _tray_srcs)
    # ...and autostart, the system volume, system stats and now playing (dil_desktop_system.cmake).
    dil_desktop_system_sources("${DIL_ROOT}" _dsys_srcs _dsys_libs)
    # ...and reading text out of pixels (dil_ocr.cmake): Tesseract fetched and
    # built at configure time, for an app that asked.
    dil_ocr_sources("${DIL_ROOT}" _ocr_srcs _ocr_libs _ocr_inc _ocr_defs)
    # ...and keeping the app alive in the background (dil_keepalive.cmake).
    dil_keepalive_sources("${DIL_ROOT}" _keepalive_srcs)
    # ...and the file toolkit (dil_files.cmake).
    dil_files_sources("${DIL_ROOT}" _files_srcs)
    # ...and video through FFmpeg (dil_video.cmake), loaded at run time.
    dil_video_sources("${DIL_ROOT}" _video_srcs _video_inc _video_defs)
    # ...and the picture formats past PNG, JPEG and GIF (dil_image_formats.cmake).
    dil_image_formats_sources("${DIL_ROOT}" _imgf_srcs _imgf_defs _imgf_libs)
    # render/ is DIL's own renderer: the draw list, the font atlas and the one
    # GL backend.
    #
    # dil_builtins.cpp is Math, the string functions and the colour functions:
    # its own translation unit, so a screen that calls none of them keeps none
    # of it after --gc-sections.
    # The document engine (dil::doc).
    set(_doc_srcs
        "${DIL_ROOT}/doc/dil_html_token.cpp"
        "${DIL_ROOT}/doc/dil_html_tree.cpp"
        "${DIL_ROOT}/doc/dil_style_syntax.cpp"
        "${DIL_ROOT}/doc/dil_style_select.cpp"
        "${DIL_ROOT}/doc/dil_style.cpp"
        "${DIL_ROOT}/doc/dil_flow.cpp"
        "${DIL_ROOT}/doc/dil_layout.cpp"
        "${DIL_ROOT}/doc/dil_document.cpp")
    set(_srcs "${DIL_ROOT}/render/dil_draw.cpp"
              "${DIL_ROOT}/render/dil_font.cpp"
              "${DIL_ROOT}/render/dil_gl.cpp"
              # dil::gpu's dispatch between backends: empty unless DIL_GPU_DISPATCH
              # (the Windows host), so it costs every other build nothing.
              "${DIL_ROOT}/render/dil_gpu.cpp"
              "${DIL_ROOT}/render/dil_path.cpp"
              # Each reached only from code dilc writes for a
              # screen that uses it -- crossing fills (every Shape), dashes,
              # containsMode, PathText.
              "${DIL_ROOT}/render/dil_path_split.cpp"
              "${DIL_ROOT}/render/dil_path_dash.cpp"
              "${DIL_ROOT}/render/dil_path_hit.cpp"
              "${DIL_ROOT}/render/dil_path_text.cpp"
              # Fills by stencil and cover: reached only from a Shape with
              # Shape.CurveRenderer or a Canvas with Canvas.FramebufferObject.
              "${DIL_ROOT}/render/dil_path_stencil.cpp"
              # gradients through a shader variant, and the ramp
              # atlas; reached only by code that draws a gradient.
              "${DIL_ROOT}/render/dil_gradient.cpp"
              # The variants a layer is drawn back through (clipRadius, shader
              # blend modes): reached only by a component that writes one.
              "${DIL_ROOT}/render/dil_layer_fx.cpp"
              # Box shadows worked out per pixel: reached only by a
              # RectangularShadow, a Rectangle's layer shadow, or a Canvas's.
              "${DIL_ROOT}/render/dil_box_shadow.cpp"
              # Distance-field text: reached only by a Text that writes
              # `renderType: Text.DilRendering`.
              "${DIL_ROOT}/render/dil_text_sdf.cpp"
              "${DIL_ROOT}/runtime/dil.cpp"
              # dil::log: logcat/stderr, and the hook dil/test listens on.
              "${DIL_ROOT}/runtime/dil_log.cpp"
              "${DIL_ROOT}/runtime/dil_input.cpp"
              "${DIL_ROOT}/runtime/dil_tap.cpp"
              "${DIL_ROOT}/runtime/dil_drag.cpp"
              "${DIL_ROOT}/runtime/dil_pinch.cpp"
              "${DIL_ROOT}/runtime/dil_wheel.cpp"
              "${DIL_ROOT}/runtime/dil_mousearea.cpp"
              "${DIL_ROOT}/runtime/dil_drop.cpp"
              "${DIL_ROOT}/runtime/dil_flick.cpp"
              "${DIL_ROOT}/runtime/dil_fling.cpp"
              "${DIL_ROOT}/runtime/dil_scrollbar.cpp"
              "${DIL_ROOT}/runtime/dil_focus.cpp"
              "${DIL_ROOT}/runtime/dil_textbuffer.cpp"
              "${DIL_ROOT}/runtime/dil_validator.cpp"
              "${DIL_ROOT}/runtime/dil_textinput.cpp"
              "${DIL_ROOT}/runtime/dil_input_mask.cpp"
              "${DIL_ROOT}/runtime/dil_item.cpp"
              "${DIL_ROOT}/runtime/dil_row.cpp"
              "${DIL_ROOT}/runtime/dil_flow.cpp"
              "${DIL_ROOT}/runtime/dil_grid.cpp"
              "${DIL_ROOT}/runtime/dil_stack.cpp"
              "${DIL_ROOT}/runtime/dil_toast.cpp"
              "${DIL_ROOT}/runtime/dil_builtins.cpp"
              # Unicode case mapping and grapheme clusters, tables included:
              # reached only by the string functions that need them.
              "${DIL_ROOT}/runtime/dil_unicode.cpp"
              # A regexp's test/search/match/replace/split: reached only by a
              # screen that uses one. The parser and the interpreter a pattern
              # made while running needs are dil_add_regex()'s, for REGEX apps.
              "${DIL_ROOT}/runtime/dil_regex.cpp"
              "${DIL_ROOT}/runtime/dil_material.cpp"
              "${DIL_ROOT}/runtime/dil_timer.cpp"
              # dil::after / dil::every, timers for an app's C++: reached only
              # by code that starts one.
              "${DIL_ROOT}/runtime/dil_after.cpp"
              # dil::SerialWorker: reached only by code
              # that makes one.
              "${DIL_ROOT}/runtime/dil_worker.cpp"
              "${DIL_ROOT}/runtime/dil_pick.cpp"
              "${DIL_ROOT}/runtime/dil_file_dialog.cpp"
              "${DIL_ROOT}/runtime/dil_request.cpp"
              # The `Query` element, over dil::sql::qry: reached only by a screen
              # that writes one, which is an app that has SQL.
              "${DIL_ROOT}/runtime/dil_query.cpp"
              "${DIL_ROOT}/runtime/dil_fontelems.cpp"
              "${DIL_ROOT}/runtime/dil_rich.cpp"
              "${DIL_ROOT}/runtime/dil_rich_parse.cpp"
              "${DIL_ROOT}/runtime/dil_rich_md.cpp"
              "${DIL_ROOT}/runtime/dil_markdown.cpp"
              "${DIL_ROOT}/runtime/dil_image.cpp"
              "${DIL_ROOT}/runtime/dil_png.cpp"
              "${DIL_ROOT}/runtime/dil_inflate.cpp"
              "${DIL_ROOT}/runtime/dil_jpeg.cpp"
              "${DIL_ROOT}/runtime/dil_gif.cpp"
              "${DIL_ROOT}/runtime/dil_shape.cpp"
              # The path elements, dashes and containsMode only some Shapes
              # use: reached through pointers dilc sets.
              "${DIL_ROOT}/runtime/dil_shape_ext.cpp"
              # fillGradient and the gradient items.
              "${DIL_ROOT}/runtime/dil_gradient_item.cpp"
              # MultiEffect and the layer.effect kinds drawn as nested layers:
              # reached through LayerAttached::fx_ops.
              "${DIL_ROOT}/runtime/dil_effects.cpp"
              # Perspective: reached through use_perspective().
              "${DIL_ROOT}/runtime/dil_perspective.cpp"
              # A ShaderEffect's setup: reached through ShaderEffectDef::apply.
              "${DIL_ROOT}/runtime/dil_shader_effect.cpp"
              # The painter for an SVG dilc compiled: reached only through the
              # icon table generated code registers, so an app with no icon
              # in it links none of this.
              "${DIL_ROOT}/runtime/dil_vicon.cpp"
              "${DIL_ROOT}/runtime/dil_glow.cpp"
              "${DIL_ROOT}/runtime/dil_rect_shadow.cpp"
              "${DIL_ROOT}/runtime/dil_tip.cpp"
              "${DIL_ROOT}/runtime/dil_anim.cpp"
              "${DIL_ROOT}/runtime/dil_easing.cpp"
              "${DIL_ROOT}/runtime/dil_animation.cpp"
              "${DIL_ROOT}/runtime/dil_anim_group.cpp"
              "${DIL_ROOT}/runtime/dil_anim_property.cpp"
              "${DIL_ROOT}/runtime/dil_anim_action.cpp"
              "${DIL_ROOT}/runtime/dil_anim_spring.cpp"
              "${DIL_ROOT}/runtime/dil_anim_smoothed.cpp"
              "${DIL_ROOT}/runtime/dil_behavior.cpp"
              "${DIL_ROOT}/runtime/dil_anim_anchor.cpp"
              "${DIL_ROOT}/runtime/dil_anim_parent.cpp"
              "${DIL_ROOT}/runtime/dil_view_transition.cpp"
              "${DIL_ROOT}/runtime/dil_model.cpp"
              "${DIL_ROOT}/runtime/dil_loader.cpp"
              "${DIL_ROOT}/runtime/dil_created.cpp"
              # dil::Signal and the connections of components and globals.
              "${DIL_ROOT}/runtime/dil_signal.cpp"
              "${DIL_ROOT}/runtime/dil_view.cpp"
              "${DIL_ROOT}/runtime/dil_pathview.cpp"
              "${DIL_ROOT}/runtime/dil_table.cpp"
              "${DIL_ROOT}/runtime/dil_tree.cpp"
              "${DIL_ROOT}/runtime/dil_checkgroup.cpp"
              "${DIL_ROOT}/runtime/dil_popup.cpp"
              "${DIL_ROOT}/runtime/dil_swipe.cpp"
              "${DIL_ROOT}/runtime/dil_nav.cpp"
              # A Navigator's back stack, links and persisted lines:
              # reached only by an app that declares a .nav.
              "${DIL_ROOT}/runtime/dil_navigator.cpp"
              "${DIL_ROOT}/runtime/dil_i18n.cpp"
              # The system's languages into dil::i18n, called by
              # the hosts (an app follows the system's language by default).
              "${DIL_ROOT}/platform/dil_i18n_host.cpp"
              # Collation (localeCompare, sortLocaleAware), NFC/NFD
              # and the language case mappings. Each its own translation unit, each
              # reached only by what names it; the root collation table comes with
              # the first, a language's tailoring with LOCALES (dil_text.cmake).
              "${DIL_ROOT}/runtime/dil_builtins_collate.cpp"
              "${DIL_ROOT}/runtime/dil_collate.cpp"
              "${DIL_ROOT}/runtime/dil_collate_root.cpp"
              "${DIL_ROOT}/runtime/dil_normalize.cpp"
              "${DIL_ROOT}/runtime/dil_locale_case.cpp"
              "${DIL_ROOT}/runtime/dil_dyntr.cpp"
              "${DIL_ROOT}/runtime/dil_date.cpp"
              # Named time zones, Date.fromString, relative time: each its own
              # translation unit, linked only by an app that says one.
              "${DIL_ROOT}/runtime/dil_date_zone.cpp"
              "${DIL_ROOT}/runtime/dil_date_parse.cpp"
              "${DIL_ROOT}/runtime/dil_date_relative.cpp"
              "${DIL_ROOT}/runtime/dil_a11y.cpp"
              "${DIL_ROOT}/runtime/dil_screen.cpp"
              # The clipboard beyond text: linked only by a screen that names it, with the
              # platform half below (dil/platform/dil_clipboard_<os>).
              "${DIL_ROOT}/runtime/dil_clipboard_rich.cpp"
              "${DIL_ROOT}/runtime/dil_clipboard_mime.cpp"
              "${DIL_ROOT}/runtime/dil_settings.cpp"
              "${DIL_ROOT}/runtime/dil_window.cpp"
              # The app's own window shown, hidden and closed-to-tray from C++ (dil::tray).
              "${DIL_ROOT}/runtime/dil_app_window.cpp"

              # dil::net. Its own translation units, like dil_builtins.cpp, so
              # an app that never names dil::net links no HTTP, no worker pool
              # and no JNI networking glue -- the linker never pulls an object
              # nothing reached. tools/size-report.ps1 is the check.
              #
              # The split goes further than "net or no net": an app that makes
              # its requests with get() links the core and the backend and none
              # of the rest, because it never names Client, Multipart or the
              # cookie jar.
              "${DIL_ROOT}/net/dil_net.cpp"
              "${DIL_ROOT}/net/dil_net_client.cpp"
              "${DIL_ROOT}/net/dil_net_body.cpp"
              "${DIL_ROOT}/net/dil_net_cookies.cpp"
              # The public suffix list, named only by the
              # jar above (and inflated with the runtime's dil_inflate.cpp).
              "${DIL_ROOT}/net/dil_net_psl.cpp"
              # The HTTP cache, installed by cache::enable()
              # through a hook the core keeps -- no enable(), none of it.
              "${DIL_ROOT}/net/dil_net_cache.cpp"
              # Proxy authentication -- the credential store and
              # the 407 notice, and the answers Android needs DIL to give
              # itself: NTLMv2, and HTTP/1.1 over a socket with a CONNECT
              # tunnel. Reached only through set_proxy_credentials(),
              # on_proxy_auth_required(), proxy_login() and enable_proxy_auth().
              "${DIL_ROOT}/net/dil_net_proxyauth.cpp"
              "${DIL_ROOT}/net/dil_net_ntlm.cpp"
              "${DIL_ROOT}/net/dil_net_h1.cpp"
              # WebSocket. The core and DIL's own framing are
              # portable; which connection is under them is per platform,
              # below. An app that never names ws:: links none of it.
              "${DIL_ROOT}/net/dil_net_ws.cpp"
              "${DIL_ROOT}/net/dil_net_ws_frame.cpp"
              "${DIL_ROOT}/net/dil_net_ws_stream.cpp"
              # WebSocket { }, the element (web_socket.dil).
              "${DIL_ROOT}/net/dil_ws_object.cpp"
              "${DIL_ROOT}/net/dil_net_status.cpp"

              # D4. Digest authentication, the two-phase (first-byte and
              # stall) timeout, UDP datagrams and the device's interface
              # addresses. Each is reached only from what names it -- through
              # a hook the core keeps, like the cookie jar -- so an app that
              # uses none of them links none, and the core pays for none.
              "${DIL_ROOT}/net/dil_net_digest.cpp"
              "${DIL_ROOT}/net/dil_net_watchdog.cpp"
              "${DIL_ROOT}/net/dil_net_udp.cpp"
              "${DIL_ROOT}/net/dil_net_image.cpp"
              "${DIL_ROOT}/net/dil_net_tcp.cpp"
              # Blocking sockets for a thread of the app's own (a server's
              # sessions, a background task): dil_net_sock.h.
              "${DIL_ROOT}/net/dil_net_sock.cpp"

              # dil::bt, Bluetooth: the platform-free half (UUIDs, names).
              # The backend is below -- Android's, or the stub everywhere else.
              # Its own translation units, so an app that names none of it
              # links none of it, Java included.
              "${DIL_ROOT}/bt/dil_bt.cpp"
              # dil::bt::Link: the remembered-device scan/
              # connect/reconnect loop, written only against dil::bt's own
              # interface (Scan, Gatt) -- so it is not Android-only itself,
              # unlike the backend below it, and needs no #if here.
              "${DIL_ROOT}/bt/dil_bt_link.cpp"
              "${DIL_ROOT}/net/dil_net_ifaddr.cpp"

              # dil::notify, dil::work and dil::push: the
              # platform-free fronts. Their backends are below, per platform.
              # Own translation units, so an app that names none of them
              # links none of them; what the APK itself must carry (classes.dex,
              # manifest entries, Firebase) comes only with dil_app()'s
              # NOTIFICATIONS, BACKGROUND_WORK, DOWNLOADS and PUSH flags.
              "${DIL_ROOT}/notify/dil_notify.cpp"
              "${DIL_ROOT}/alarm/dil_alarm.cpp"
              "${DIL_ROOT}/work/dil_work.cpp"
              "${DIL_ROOT}/work/dil_work_download.cpp"
              "${DIL_ROOT}/push/dil_push.cpp"

              # The .req layer, under the classes dilc generates from a .req.
              # Four translation units for the same reason as everything
              # above: an app that names no request links none of them, one
              # that uses only the generated classes links the first and not
              # the second, because it never names make_request(), and the
              # third -- the mapping a `result json ...` leans on -- comes in
              # only when a .req actually declares one. The fourth is where
              # {cache}, {files} and {external} come from, reached from the
              # first alone, so no .req means no platform-directory code.
              "${DIL_ROOT}/net/dil_net_req.cpp"
              "${DIL_ROOT}/net/dil_net_req_map.cpp"
              "${DIL_ROOT}/net/dil_net_req_json.cpp"
              "${DIL_ROOT}/net/dil_net_req_dirs.cpp"

              # dil::json, and the one function that joins it to dil::net.
              # Two translation units for the same reason: an app that never
              # parses links no parser, and an app that fetches without
              # parsing links neither of these.
              "${DIL_ROOT}/json/dil_json.cpp"
              "${DIL_ROOT}/json/dil_json_net.cpp"
              # The streaming parser (Parser, Reader,
              # ElementStream), and its one bridge to dil::net.
              "${DIL_ROOT}/json/dil_json_stream.cpp"
              "${DIL_ROOT}/json/dil_json_net_stream.cpp"

              # dil::dyn, layouts from data (dil_app's DYNAMIC). Own
              # translation units like the rest: an app that never names a Host
              # or a Tree links none of it, one that never fetches links no
              # dil::net for it, and the Ed25519 check comes in only with
              # build_signed() or fetch().
              "${DIL_ROOT}/dyn/dil_dyn.cpp"
              "${DIL_ROOT}/dyn/dil_dyn_doc.cpp"
              "${DIL_ROOT}/dyn/dil_dyn_sign.cpp"
              "${DIL_ROOT}/dyn/dil_dyn_net.cpp"

              # dil::zip and dil::xml, the readers for what an app opens (an
              # EPUB, a package document). Own translation units, so an app
              # that names neither links neither; the zip reader shares its
              # inflate with the PNG decoder rather than carrying a second.
              "${DIL_ROOT}/zip/dil_zip.cpp"
              "${DIL_ROOT}/zip/dil_zip_writer.cpp"
              "${DIL_ROOT}/xml/dil_xml.cpp"

              # dil::doc: an HTML chapter laid out and paginated,
              # and DocumentPage, the
              # element that puts one on screen. Own translation units, so an
              # app that never names DocumentPage links none of this.
              ${_doc_srcs}
              "${DIL_ROOT}/runtime/dil_document_page.cpp"

              # PaintedItem and Painter: an element the app's own C++ draws,
              # declared with `native element`. Own translation unit, so an app
              # that declares none links none of it.
              "${DIL_ROOT}/runtime/dil_painted.cpp"
              # Canvas: a Context2D subset on the same
              # Painter. Own translation unit, so an app with no Canvas links
              # none of it.
              "${DIL_ROOT}/runtime/dil_canvas.cpp"
              # MultiPointTouchArea: grabs every point inside
              # it, unlike MouseArea's one. Own translation unit, so a screen
              # with no MultiPointTouchArea links none of it.
              "${DIL_ROOT}/runtime/dil_touch.cpp"
              "${DIL_ROOT}/runtime/dil_grab.cpp"
              "${DIL_ROOT}/runtime/dil_deflate.cpp"
              "${DIL_ROOT}/runtime/dil_png_write.cpp"
              "${DIL_ROOT}/runtime/dil_jpeg_write.cpp"
              "${DIL_ROOT}/runtime/dil_qr.cpp"
              "${DIL_ROOT}/runtime/dil_trace.cpp"
              # dil::wav: a WAV writer and reader, next to
              # the image encoders above. Own translation unit.
              "${DIL_ROOT}/runtime/dil_wav.cpp"

              # dil::secret: a password sealed under a key the platform keeps
              # (AndroidKeyStore through the embedded dex, DPAPI on Windows).
              "${DIL_ROOT}/support/dil_secret.cpp"

              # dil::crypto: random bytes, SHA-256/HMAC, SHA-1, MD5, BLAKE2b, Argon2id,
              # AES-256-GCM, base64. One translation unit per primitive, so an
              # app links only what it names (Argon2id brings BLAKE2b along).
              "${DIL_ROOT}/crypto/dil_crypto_util.cpp"
              "${DIL_ROOT}/crypto/dil_crypto_sha256.cpp"
              "${DIL_ROOT}/crypto/dil_crypto_sha1.cpp"
              "${DIL_ROOT}/crypto/dil_crypto_md5.cpp"
              "${DIL_ROOT}/crypto/dil_crypto_blake2b.cpp"
              "${DIL_ROOT}/crypto/dil_crypto_argon2.cpp"
              "${DIL_ROOT}/crypto/dil_crypto_aes.cpp"

              # dil::color, Material 3's dynamic colour (the Material You
              # style's Theme reads it), and the part of Google's Material Color
              # Utilities it stands on. Reached only from what names it, so an
              # app on any other style links none of it.
              "${DIL_ROOT}/color/dil_dynamic_color.cpp"
              "${DIL_ROOT}/third_party/mcu/cam/cam.cc"
              "${DIL_ROOT}/third_party/mcu/cam/hct.cc"
              "${DIL_ROOT}/third_party/mcu/cam/hct_solver.cc"
              "${DIL_ROOT}/third_party/mcu/cam/viewing_conditions.cc"
              "${DIL_ROOT}/third_party/mcu/contrast/contrast.cc"
              "${DIL_ROOT}/third_party/mcu/dislike/dislike.cc"
              "${DIL_ROOT}/third_party/mcu/quantize/lab.cc"
              "${DIL_ROOT}/third_party/mcu/temperature/temperature_cache.cc"
              "${DIL_ROOT}/third_party/mcu/utils/utils.cc")
    if(ANDROID)
        list(APPEND _srcs "${DIL_ROOT}/support/dil_android.cpp"
                          "${DIL_ROOT}/support/dil_android_result.cpp"
                          "${DIL_ROOT}/platform/dil_platform_android.cpp"
                          "${DIL_ROOT}/platform/dil_clipboard_android.cpp"
                          "${DIL_ROOT}/net/dil_net_android.cpp"
                          "${DIL_ROOT}/net/dil_net_socket_android.cpp"
                          "${DIL_ROOT}/net/dil_net_ws_android.cpp"
                          "${DIL_ROOT}/net/dil_net_status_android.cpp"
                          "${DIL_ROOT}/bt/dil_bt_android.cpp"
                          "${DIL_ROOT}/notify/dil_notify_android.cpp"
                          "${DIL_ROOT}/alarm/dil_alarm_android.cpp"
                          "${DIL_ROOT}/notify/dil_system_toast_android.cpp"
                          "${DIL_ROOT}/work/dil_work_android.cpp"
                          "${DIL_ROOT}/push/dil_push_android.cpp")

        # dil::toast::system_show()'s Java (DilSystemToast.java): a dex of its
        # own in an object of its own, like dil::bt's -- loaded from memory and
        # linked only when system_show() is named. Built only for SYSTEM_TOAST
        # (dil_bt_toast.cmake); without it, using system_show() fails to link.
        if(NOT DIL_SYSTEM_TOAST)
        elseif(DIL_JAVAC AND DIL_D8 AND DIL_ANDROID_JAR)
            set(_st_java "${DIL_ROOT}/notify/android/embedded/DilSystemToast.java")
            set(_st_work "${CMAKE_BINARY_DIR}/dil_system_toast")
            set(_st_cpp  "${_st_work}/dil_system_toast_dex.cpp")
            add_custom_command(
                OUTPUT  "${_st_cpp}"
                COMMAND "${CMAKE_COMMAND}" -E remove_directory "${_st_work}/classes"
                COMMAND "${CMAKE_COMMAND}" -E make_directory "${_st_work}/classes"
                COMMAND "${DIL_JAVAC}" -source 8 -target 8 -Xlint:-options -nowarn
                        -bootclasspath "${DIL_ANDROID_JAR}" -d "${_st_work}/classes" "${_st_java}"
                COMMAND "${CMAKE_COMMAND}" "-DCLASSES=${_st_work}/classes" "-DD8=${DIL_D8}"
                        "-DJAR=${DIL_ANDROID_JAR}" "-DOUT=${_st_work}" "-DCPP=${_st_cpp}"
                        "-DNS=notify" "-DSYMBOL=kSystemToastDex"
                        -P "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                DEPENDS "${_st_java}" "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                COMMENT "DIL: the system toast's Java, javac and d8 into libmain.so"
                VERBATIM)
            list(APPEND _srcs "${_st_cpp}")
        else()
            list(APPEND _srcs "${DIL_ROOT}/notify/dil_system_toast_dex_none.cpp")
        endif()

        # dil::bt's Java (dil/bt/android/DilBluetooth.java): a dex of its own,
        # as dil::bt::kBluetoothDex, in an object of its own -- referenced only
        # from dil_bt_android.cpp, so it reaches libmain.so only with it. Built
        # only for BLUETOOTH (dil_bt_toast.cmake); without it, using dil::bt
        # fails to link.
        if(NOT DIL_BLUETOOTH)
        elseif(DIL_JAVAC AND DIL_D8 AND DIL_ANDROID_JAR)
            set(_bt_java "${DIL_ROOT}/bt/android/DilBluetooth.java")
            set(_bt_work "${CMAKE_BINARY_DIR}/dil_bt")
            set(_bt_cpp  "${_bt_work}/dil_bt_dex.cpp")
            add_custom_command(
                OUTPUT  "${_bt_cpp}"
                COMMAND "${CMAKE_COMMAND}" -E remove_directory "${_bt_work}/classes"
                COMMAND "${CMAKE_COMMAND}" -E make_directory "${_bt_work}/classes"
                COMMAND "${DIL_JAVAC}" -source 8 -target 8 -Xlint:-options -nowarn
                        -bootclasspath "${DIL_ANDROID_JAR}" -d "${_bt_work}/classes" "${_bt_java}"
                COMMAND "${CMAKE_COMMAND}" "-DCLASSES=${_bt_work}/classes" "-DD8=${DIL_D8}"
                        "-DJAR=${DIL_ANDROID_JAR}" "-DOUT=${_bt_work}" "-DCPP=${_bt_cpp}"
                        "-DNS=bt" "-DSYMBOL=kBluetoothDex"
                        -P "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                DEPENDS "${_bt_java}" "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                COMMENT "DIL: dil::bt's Java, javac and d8 into libmain.so"
                VERBATIM)
            list(APPEND _srcs "${_bt_cpp}")
        else()
            list(APPEND _srcs "${DIL_ROOT}/bt/dil_bt_dex_none.cpp")
        endif()

        # The input method bridge and the accessibility bridge: every
        # .java under support/android/dil/, compiled by javac and d8 into one
        # dex and carried in libmain.so as bytes, so the APK keeps no
        # classes.dex. Given no JDK -- build.ps1 passes what it finds -- a
        # stub instead, and editors hear raw key events and TalkBack sees an
        # empty window.
        if(DIL_JAVAC AND DIL_D8 AND DIL_ANDROID_JAR)
            set(_java_srcs "${DIL_ROOT}/support/android/dil/DilInputView.java"
                           "${DIL_ROOT}/support/android/dil/DilAccessView.java"
                           "${DIL_ROOT}/support/android/dil/DilTrustAll.java"
                           "${DIL_ROOT}/support/android/dil/DilPinning.java"
                           "${DIL_ROOT}/support/android/dil/DilSecret.java")
            # TalkBack's bridge only for an app that asks for ACCESSIBILITY.
            dil_a11y_filter_sources(_java_srcs)
            if(DIL_ACCESSIBILITY)
                set(_input_what "the input method and accessibility bridges")
            else()
                set(_input_what "the input method bridge")
            endif()
            set(_work    "${CMAKE_BINARY_DIR}/dil_input")
            set(_dex_cpp "${_work}/dil_input_dex.cpp")
            add_custom_command(
                OUTPUT  "${_dex_cpp}"
                COMMAND "${CMAKE_COMMAND}" -E remove_directory "${_work}/classes"
                COMMAND "${CMAKE_COMMAND}" -E make_directory "${_work}/classes"
                COMMAND "${DIL_JAVAC}" -source 8 -target 8 -Xlint:-options -nowarn
                        -bootclasspath "${DIL_ANDROID_JAR}" -d "${_work}/classes" ${_java_srcs}
                COMMAND "${CMAKE_COMMAND}" "-DCLASSES=${_work}/classes" "-DD8=${DIL_D8}"
                        "-DJAR=${DIL_ANDROID_JAR}" "-DOUT=${_work}" "-DCPP=${_dex_cpp}"
                        -P "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                DEPENDS ${_java_srcs} "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                COMMENT "DIL: ${_input_what}, javac and d8 into libmain.so"
                VERBATIM)
            list(APPEND _srcs "${_dex_cpp}")
        else()
            list(APPEND _srcs "${DIL_ROOT}/support/android/dil_input_dex_none.cpp")
        endif()
    else()
        list(APPEND _srcs "${DIL_ROOT}/support/dil_desktop.cpp"
                          "${DIL_ROOT}/support/dil_desktop_pick.cpp"
                          "${DIL_ROOT}/platform/dil_platform_desktop.cpp")
        # Bluetooth: a WinRT BLE central in a Windows build; none
        # elsewhere off the phone (the preview says "unsupported").
        if(WIN32 AND DIL_PLATFORM STREQUAL "windows")
            list(APPEND _srcs "${DIL_ROOT}/bt/dil_bt_win32.cpp")
        elseif(DIL_PLATFORM STREQUAL "macos" OR DIL_PLATFORM STREQUAL "ios")
            # A CoreBluetooth LE central (the same file on iOS).
            list(APPEND _srcs "${DIL_ROOT}/bt/dil_bt_apple.mm")
        elseif(DIL_PLATFORM STREQUAL "linux")
            # A BlueZ GATT central over DIL's own D-Bus client.
            list(APPEND _srcs "${DIL_ROOT}/bt/dil_bt_bluez.cpp")
        else()
            list(APPEND _srcs "${DIL_ROOT}/bt/dil_bt_none.cpp")
        endif()
        # Notifications and background work: WinRT toasts, Task Scheduler and
        # BITS in a Windows build, and the alarm clock over
        # both; nothing in the preview. No push transport off
        # the phone, and no system toast (DIL's drawn one).
        if(WIN32 AND DIL_PLATFORM STREQUAL "windows")
            list(APPEND _srcs "${DIL_ROOT}/notify/dil_notify_win32.cpp"
                              "${DIL_ROOT}/work/dil_work_win32.cpp"
                              "${DIL_ROOT}/alarm/dil_alarm_win32.cpp")
        elseif(DIL_PLATFORM STREQUAL "linux")
            # org.freedesktop.Notifications, and systemd user timers that start the program for a
            # scheduled notification, a background task or an alarm (D92 stage 4).
            list(APPEND _srcs "${DIL_ROOT}/notify/dil_notify_linux.cpp"
                              "${DIL_ROOT}/work/dil_work_linux.cpp"
                              "${DIL_ROOT}/alarm/dil_alarm_linux.cpp")
        elseif(DIL_PLATFORM STREQUAL "macos")
            # Local notifications through UNUserNotificationCenter (rdil's D91); background work and
            # alarms through LaunchAgents that start the program, and a message port the running
            # instance answers a launch on (D92 stage 4).
            list(APPEND _srcs "${DIL_ROOT}/notify/dil_notify_apple.mm"
                              "${DIL_ROOT}/work/dil_work_macos.cpp"
                              "${DIL_ROOT}/alarm/dil_alarm_macos.cpp"
                              "${DIL_ROOT}/support/macos/dil_launch_agents.cpp"
                              "${DIL_ROOT}/support/macos/dil_instance_port.cpp")
        elseif(DIL_PLATFORM STREQUAL "ios")
            # Local notifications through UNUserNotificationCenter; background work through
            # BGTaskScheduler and alarms through AlarmKit, else notifications (D92 stage 4).
            list(APPEND _srcs "${DIL_ROOT}/notify/dil_notify_apple.mm"
                              "${DIL_ROOT}/work/dil_work_ios.mm"
                              "${DIL_ROOT}/alarm/dil_alarm_ios.mm")
        else()
            list(APPEND _srcs "${DIL_ROOT}/notify/dil_notify_none.cpp"
                              "${DIL_ROOT}/work/dil_work_none.cpp"
                              "${DIL_ROOT}/alarm/dil_alarm_none.cpp")
        endif()
        list(APPEND _srcs "${DIL_ROOT}/notify/dil_system_toast_none.cpp")
        if(DIL_PLATFORM STREQUAL "macos" OR DIL_PLATFORM STREQUAL "ios")
            # APNs (D92 stage 4): the token and data pushes through the app delegate.
            list(APPEND _srcs "${DIL_ROOT}/push/dil_push_apple.mm")
        else()
            list(APPEND _srcs "${DIL_ROOT}/push/dil_push_none.cpp")
        endif()
        if(DIL_PLATFORM STREQUAL "linux")
            # The Linux desktop: dlopen()ed Wayland / X11 / EGL / xkbcommon / fontconfig; the
            # protocol bindings are generated (dil_app_linux.cmake adds them).
            list(APPEND _srcs "${DIL_ROOT}/support/dil_dl.cpp"
                              "${DIL_ROOT}/support/linux/dil_wl.cpp"
                              "${DIL_ROOT}/support/linux/dil_desktop_linux.cpp"
                              "${DIL_ROOT}/support/linux/dil_desktop_display.cpp"
                              "${DIL_ROOT}/support/linux/dil_desktop_wayland.cpp"
                              "${DIL_ROOT}/support/linux/dil_desktop_x11.cpp"
                              "${DIL_ROOT}/support/linux/dil_egl.cpp"
                              "${DIL_ROOT}/support/dil_desktop_windows.cpp"
                              "${DIL_ROOT}/support/dil_desktop_host.cpp"
                              "${DIL_ROOT}/support/linux/dil_fonts_linux.cpp"
                              # Our own D-Bus client and what rides on it: the XDG portals (settings, file
                              # dialogs, open-uri, inhibit), the Secret Service, single instance.
                              "${DIL_ROOT}/support/dil_dbus.cpp"
                              # systemd user timers: dil::work, dil::alarm and scheduled notifications
                              # start the program later with it (D92 stage 4).
                              "${DIL_ROOT}/support/linux/dil_user_timers.cpp"
                              "${DIL_ROOT}/platform/dil_platform_linux.cpp"
                              # CAMERA's V4L2 capture (D92 stage 4): reached only with DIL_CAMERA.
                              "${DIL_ROOT}/platform/dil_camera_v4l2.cpp"
                              "${DIL_ROOT}/platform/dil_clipboard_linux.cpp"
                              # The Vulkan backend, opt-in at run time (--renderer vulkan).
                              "${DIL_ROOT}/render/dil_vulkan.cpp")
            # libcurl (dlopen) for requests, our sockets + libcurl's TLS for WebSockets, NetworkManager over our
            # own D-Bus client or rtnetlink for reachability.
            list(APPEND _srcs "${DIL_ROOT}/net/dil_net_curl.cpp"
                              "${DIL_ROOT}/net/dil_net_ws_curl.cpp"
                              "${DIL_ROOT}/net/dil_net_status_linux.cpp")
        elseif(DIL_PLATFORM STREQUAL "macos")
            # The Mac desktop: the Cocoa layer and host shapes shared with Linux, Metal and GL (through
            # the OpenGL framework, dlsym'd), the platform services, CoreText fonts.
            list(APPEND _srcs "${DIL_ROOT}/support/dil_dl.cpp"
                              "${DIL_ROOT}/support/dil_desktop_host.cpp"
                              "${DIL_ROOT}/support/dil_desktop_windows.cpp"
                              "${DIL_ROOT}/support/macos/dil_desktop_cocoa.mm"
                              "${DIL_ROOT}/support/apple/dil_fonts_apple.mm"
                              "${DIL_ROOT}/support/macos/dil_a11y_cocoa.mm"
                              "${DIL_ROOT}/platform/dil_platform_macos.mm"
                              "${DIL_ROOT}/platform/dil_clipboard_apple.mm"
                              "${DIL_ROOT}/render/dil_metal.mm")
            # The system libcurl (dlopen'd from the shared cache) for requests and WebSockets, decision 12 amended;
            # NWPathMonitor for reachability.
            list(APPEND _srcs "${DIL_ROOT}/net/dil_net_curl.cpp"
                              "${DIL_ROOT}/net/dil_net_ws_curl.cpp"
                              "${DIL_ROOT}/net/dil_net_status_apple.mm")
        elseif(DIL_PLATFORM STREQUAL "ios")
            # The iPhone and iPad: the UIKit layer, CoreText fonts (shared with the Mac), the platform
            # services, VoiceOver; Metal and GLES 3 through EAGL. NSURLSession for requests, NWPathMonitor for
            # reachability.
            list(APPEND _srcs "${DIL_ROOT}/support/dil_desktop_host.cpp"
                              "${DIL_ROOT}/support/ios/dil_view_uikit.mm"
                              "${DIL_ROOT}/support/ios/dil_a11y_uikit.mm"
                              "${DIL_ROOT}/support/apple/dil_fonts_apple.mm"
                              "${DIL_ROOT}/platform/dil_platform_ios.mm"
                              "${DIL_ROOT}/platform/dil_clipboard_apple.mm"
                              "${DIL_ROOT}/render/dil_metal.mm"
                              "${DIL_ROOT}/net/dil_net_apple.mm"
                              "${DIL_ROOT}/net/dil_net_ws_apple.mm"
                              "${DIL_ROOT}/net/dil_net_status_apple.mm")
        elseif(WIN32)
            # WinHTTP, and the Network List Manager for reachability.
            list(APPEND _srcs "${DIL_ROOT}/support/dil_desktop_win32.cpp"
                              # drags from other apps onto DropArea
                              "${DIL_ROOT}/support/dil_drop_win32.cpp"
                              # the clipboard beyond text (C5)
                              "${DIL_ROOT}/platform/dil_clipboard_win32.cpp"
                              "${DIL_ROOT}/support/dil_win32_surface.cpp"
                              "${DIL_ROOT}/support/dil_win32_theme.cpp"
                              "${DIL_ROOT}/support/dil_win32_uia.cpp"
                              "${DIL_ROOT}/render/dil_d3d11.cpp"
                              # DirectWrite's glyphs (font::set_raster): reached only
                              # by an app that calls it; dwrite.dll loaded at run time.
                              "${DIL_ROOT}/render/dil_font_dwrite.cpp"
                              "${DIL_ROOT}/platform/dil_platform_win32.cpp"
                              "${DIL_ROOT}/net/dil_net_win32.cpp"
                              "${DIL_ROOT}/net/dil_net_status_win32.cpp"
                              "${DIL_ROOT}/net/dil_net_ws_win32.cpp")
        else()
            # A desktop with no backend of its own: every request comes back
            # Error::Unsupported, and the network is whatever it was.
            list(APPEND _srcs "${DIL_ROOT}/net/dil_net_desktop.cpp"
                              "${DIL_ROOT}/net/dil_net_ws_none.cpp")
        endif()
    endif()

    # dil::audio's Java for Android's audio focus (DilAudioFocus.java): a dex of
    # its own, embedded like dil::bt's, with AUDIO only.
    if(ANDROID AND DIL_AUDIO)
        if(DIL_JAVAC AND DIL_D8 AND DIL_ANDROID_JAR)
            set(_au_java "${DIL_ROOT}/audio/android/DilAudioFocus.java")
            set(_au_work "${CMAKE_BINARY_DIR}/dil_audio")
            set(_au_cpp  "${_au_work}/dil_audio_dex.cpp")
            add_custom_command(
                OUTPUT  "${_au_cpp}"
                COMMAND "${CMAKE_COMMAND}" -E remove_directory "${_au_work}/classes"
                COMMAND "${CMAKE_COMMAND}" -E make_directory "${_au_work}/classes"
                COMMAND "${DIL_JAVAC}" -source 8 -target 8 -Xlint:-options -nowarn
                        -bootclasspath "${DIL_ANDROID_JAR}" -d "${_au_work}/classes" "${_au_java}"
                COMMAND "${CMAKE_COMMAND}" "-DCLASSES=${_au_work}/classes" "-DD8=${DIL_D8}"
                        "-DJAR=${DIL_ANDROID_JAR}" "-DOUT=${_au_work}" "-DCPP=${_au_cpp}"
                        "-DNS=audio" "-DSYMBOL=kAudioFocusDex"
                        -P "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                DEPENDS "${_au_java}" "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                COMMENT "DIL: dil::audio's focus Java, javac and d8 into libmain.so"
                VERBATIM)
            list(APPEND _audio_srcs "${_au_cpp}")
        else()
            list(APPEND _audio_srcs "${DIL_ROOT}/audio/dil_audio_dex_none.cpp")
        endif()
    endif()

    # IMAGE_HEIC on Android: DilHeic.java, a dex of its own embedded like
    # dil::audio's, built only for an app that asked.
    if(ANDROID AND DIL_IMAGE_HEIC)
        if(DIL_JAVAC AND DIL_D8 AND DIL_ANDROID_JAR)
            set(_heic_java "${DIL_ROOT}/runtime/android/DilHeic.java")
            set(_heic_work "${CMAKE_BINARY_DIR}/dil_heic")
            set(_heic_cpp  "${_heic_work}/dil_heic_dex.cpp")
            add_custom_command(
                OUTPUT  "${_heic_cpp}"
                COMMAND "${CMAKE_COMMAND}" -E remove_directory "${_heic_work}/classes"
                COMMAND "${CMAKE_COMMAND}" -E make_directory "${_heic_work}/classes"
                COMMAND "${DIL_JAVAC}" -source 8 -target 8 -Xlint:-options -nowarn
                        -bootclasspath "${DIL_ANDROID_JAR}" -d "${_heic_work}/classes" "${_heic_java}"
                COMMAND "${CMAKE_COMMAND}" "-DCLASSES=${_heic_work}/classes" "-DD8=${DIL_D8}"
                        "-DJAR=${DIL_ANDROID_JAR}" "-DOUT=${_heic_work}" "-DCPP=${_heic_cpp}"
                        "-DNS=image" "-DSYMBOL=kHeicDex"
                        -P "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                DEPENDS "${_heic_java}" "${DIL_ROOT}/support/android/dex_to_cpp.cmake"
                COMMENT "DIL: IMAGE_HEIC's Java, javac and d8 into libmain.so"
                VERBATIM)
            list(APPEND _imgf_srcs "${_heic_cpp}")
        else()
            list(APPEND _imgf_srcs "${DIL_ROOT}/runtime/dil_heic_dex_none.cpp")
        endif()
    endif()

    list(APPEND _srcs ${_text_support} ${_audio_srcs} ${_inbound_srcs} ${_imgf_srcs} ${_process_srcs}
                      ${_media_srcs} ${_tray_srcs} ${_keepalive_srcs} ${_dsys_srcs} ${_ocr_srcs} ${_files_srcs} ${_video_srcs})

    # A debug build's live inspector.
    if(DIL_DEBUG)
        list(APPEND _srcs "${DIL_ROOT}/runtime/dil_reflect.cpp" "${DIL_ROOT}/debug/dil_inspect.cpp")
    endif()
    # ACCESSIBILITY not asked for (dil_a11y.cmake): no platform bridge compiled in.
    dil_a11y_filter_sources(_srcs)
    add_library(dil_support STATIC ${_srcs})
    target_compile_features(dil_support PUBLIC cxx_std_17)
    if(_text_defs)
        target_compile_definitions(dil_support PRIVATE ${_text_defs})
    endif()
    if(_audio_defs)
        target_compile_definitions(dil_support PRIVATE ${_audio_defs})
    endif()
    if(_inbound_defs)
        target_compile_definitions(dil_support PRIVATE ${_inbound_defs})
    endif()
    if(_imgf_defs)
        target_compile_definitions(dil_support PRIVATE ${_imgf_defs})
    endif()
    if(_imgf_libs)
        target_link_libraries(dil_support PUBLIC ${_imgf_libs})
    endif()
    if(_audio_libs)
        target_link_libraries(dil_support PUBLIC ${_audio_libs})
    endif()
    if(_media_libs)
        target_link_libraries(dil_support PUBLIC ${_media_libs})
    endif()
    if(_dsys_libs)
        target_link_libraries(dil_support PUBLIC ${_dsys_libs})
    endif()
    if(_video_inc)
        target_include_directories(dil_support PRIVATE ${_video_inc})
    endif()
    if(_video_defs)
        target_compile_definitions(dil_support PRIVATE ${_video_defs})
    endif()
    if(_ocr_libs)
        target_link_libraries(dil_support PUBLIC ${_ocr_libs})
        target_include_directories(dil_support PRIVATE ${_ocr_inc})
        target_compile_definitions(dil_support PRIVATE ${_ocr_defs})
    endif()
    if(_text_inc)
        target_include_directories(dil_support PRIVATE ${_text_inc})
    endif()
    # The locale tables register themselves before main(), so they go into the
    # app itself: an object nothing refers to would be dropped from a static
    # library.
    if(_text_srcs)
        target_sources(${consumer} PRIVATE ${_text_srcs})
    endif()

    # Direct3D 11's shaders: dil/render/dil_d3d11.hlsl compiled
    # by fxc into headers dil_d3d11.cpp includes, so no d3dcompiler at run time.
    if(WIN32 AND (DIL_PLATFORM STREQUAL "windows" OR DIL_TEST_D3D11))
        _dil_d3d11_shaders(_d3d11_dir)
        target_include_directories(dil_support PRIVATE "${_d3d11_dir}")
        add_dependencies(dil_support dil_d3d11_shaders)
        # Only the sources waiting on the headers include it (_dil_share_support_detach).
        set_property(TARGET dil_support APPEND PROPERTY DIL_SS_PAIRED_INCLUDES "${_d3d11_dir}")
    endif()

    # So both the app and anything generated can say #include "dil/...".
    target_include_directories(dil_support PUBLIC "${DIL_INCLUDE_ROOT}")

    if(ANDROID)
        # GLESv3 for dil_gl.cpp, the one place DIL calls OpenGL.
        target_link_libraries(dil_support PUBLIC android log GLESv3)
    elseif(DIL_PLATFORM STREQUAL "linux")
        # GL, EGL and the rest are dlopen()ed: nothing but libc and friends to link. DIL_LINUX_DESKTOP says the
        # Linux desktop layer (dil/support/linux) is in this build -- a plain host build of a test is Linux too,
        # without it.
        target_link_libraries(dil_support PUBLIC m dl pthread rt)
        target_compile_definitions(dil_support PUBLIC DIL_LINUX_DESKTOP=1)
    elseif(DIL_PLATFORM STREQUAL "macos" OR DIL_PLATFORM STREQUAL "ios")
        # DIL's built-in shaders as MSL, made by dilc for the Metal backend (the same on iOS).
        set(_mtl_dir "${CMAKE_BINARY_DIR}/gen/mtl")
        add_custom_command(
            OUTPUT  "${_mtl_dir}/dil_msl_builtins.h"
            COMMAND "${CMAKE_COMMAND}" -E make_directory "${_mtl_dir}"
            COMMAND "${DILC_EXE}" --msl-builtins "${_mtl_dir}/dil_msl_builtins.h"
            DEPENDS "${DILC_EXE}" dilc_host
            COMMENT "dilc --msl-builtins"
            VERBATIM)
        set_source_files_properties("${DIL_ROOT}/render/dil_metal.mm" "${DIL_ROOT}/render/dil_gradient.cpp"
                                    "${DIL_ROOT}/render/dil_layer_fx.cpp" "${DIL_ROOT}/render/dil_box_shadow.cpp"
                                    "${DIL_ROOT}/render/dil_text_sdf.cpp" PROPERTIES
            OBJECT_DEPENDS "${_mtl_dir}/dil_msl_builtins.h")
        target_include_directories(dil_support PRIVATE "${_mtl_dir}")
        set_property(TARGET dil_support APPEND PROPERTY DIL_SS_PAIRED_INCLUDES "${_mtl_dir}")
        # Frameworks only; GL itself is dlsym'd from the OpenGL framework. DIL_MACOS_DESKTOP says the Cocoa
        # layer (dil/support/macos) is in this build -- a plain host build of a test on a Mac has none.
        # DIL_IOS_HOST is the same for the UIKit layer (dil/support/ios).
        if(DIL_PLATFORM STREQUAL "ios")
            target_link_libraries(dil_support PUBLIC ${DIL_IOS_FRAMEWORKS})
            target_compile_definitions(dil_support PUBLIC DIL_IOS_HOST=1)
        else()
            target_link_libraries(dil_support PUBLIC ${DIL_MACOS_FRAMEWORKS})
            target_compile_definitions(dil_support PUBLIC DIL_MACOS_DESKTOP=1)
        endif()
        target_compile_options(dil_support PRIVATE $<$<COMPILE_LANGUAGE:OBJCXX>:-fobjc-arc>)
    else()
        find_package(OpenGL)
        if(OPENGL_FOUND)
            target_link_libraries(dil_support PUBLIC ${OPENGL_gl_LIBRARY})
        elseif(WIN32)
            target_link_libraries(dil_support PUBLIC opengl32)
        endif()
    endif()

    # Inherit the consuming target's compile settings.
    #
    # This is not tidiness, it is correctness: a definition that changes what a
    # shared header declares, set for the app but not for dil_support, is a
    # silent and very confusing failure. The flags matter too: a library built
    # with default visibility, without
    # -Oz and outside -flto would cost real size in a binary tuned this hard.
    #
    # Requires that dil_add_ui() is called after the app's options and
    # definitions are set. The include() in the root CMakeLists is positioned
    # accordingly.
    foreach(_prop COMPILE_OPTIONS COMPILE_DEFINITIONS INCLUDE_DIRECTORIES)
        get_target_property(_v ${consumer} ${_prop})
        if(_v)
            set_property(TARGET dil_support APPEND PROPERTY ${_prop} ${_v})
        endif()
    endforeach()

    # The frame's hottest loops built for speed rather than size: the draw
    # list (recording, replay, damage hashing), painting, layout and the views'
    # placement. On a phone's small cores, where a busy frame thread is left
    # (Perfetto, 2026-10-30), -Oz's outlined and un-inlined loops cost frames
    # (with the hashing reworked, the damage step went from 1.4 ms to 0.7 ms);
    # the four files cost about 75 KB of a stripped library. Off with
    # -DDIL_SPEED_HOT=OFF; a debug build keeps its -O0.
    if(ANDROID AND DIL_SPEED_HOT AND NOT DIL_DEBUG)
        set_source_files_properties(
            "${DIL_ROOT}/render/dil_draw.cpp" "${DIL_ROOT}/runtime/dil.cpp"
            "${DIL_ROOT}/runtime/dil_item.cpp" "${DIL_ROOT}/runtime/dil_view.cpp"
            TARGET_DIRECTORY dil_support
            PROPERTIES COMPILE_OPTIONS "-O2")
    endif()

    # A test run's projects, and the apps on an installed DIL version, share one
    # dil_support per set of flags (dil/cmake/dil_shared_support.cmake); nothing
    # unless DIL_SHARED_SUPPORT_DIR. For an app on an installed DIL the recipe is
    # taken at the end of the directory, once dil_support is final: the platform's
    # dil_app() goes on changing it after this (Linux's generated Wayland and
    # Vulkan headers, dil_add_sql's DIL_SQL_SYSTEM), and a recipe taken now would
    # build a library that disagrees with the app. The test harness keeps the
    # immediate call its suites were written against.
    if(DIL_SHARED_SUPPORT_BUILD)
        cmake_language(EVAL CODE
            "cmake_language(DEFER DIRECTORY [[${CMAKE_CURRENT_SOURCE_DIR}]] CALL _dil_share_support [[${consumer}]])")
    else()
        _dil_share_support(${consumer})
    endif()
endfunction()

# ---------------------------------------------------------------------------
# The controls DIL ships with
# ---------------------------------------------------------------------------
#
# dil/controls/*/*.dil are components written in DIL, and they are compiled the
# same way an app's own .dil is: dilc reads one because a screen wrote its name,
# and the class it generates has to exist somewhere. So they join the codegen
# list, and the linker drops what nothing reached -- an app that uses no Button
# ends up with no Button in it, at the cost of compiling one.
#
# Controls come in styles. dil/controls/common holds what every style
# shares -- a control's behaviour and the holders its art goes in -- and
# dil/controls/<style> the art and the Theme global. A file in the style's
# directory wins over one of the same name in common/.
#
# A control the app declares itself wins: if one of its .dil files declares a
# component (or a global) with the same name, the shipped one is left out
# entirely, so there is one class of that name rather than two.
set(DIL_STYLES material simple material2 materialp fluent cupertino materialyou)
set(DIL_DEFAULT_STYLE material)

function(_dil_check_style style)
    if(NOT style IN_LIST DIL_STYLES)
        message(FATAL_ERROR "DIL: unknown STYLE '${style}'; the styles are ${DIL_STYLES}")
    endif()
endfunction()

function(_dil_controls out_var style)
    set(_use "")
    file(GLOB _styled "${DIL_ROOT}/controls/${style}/*.dil")
    file(GLOB _common "${DIL_ROOT}/controls/common/*.dil")
    set(_controls ${_styled})
    foreach(_ctl IN LISTS _common)
        get_filename_component(_n "${_ctl}" NAME)
        if(NOT EXISTS "${DIL_ROOT}/controls/${style}/${_n}")
            list(APPEND _controls "${_ctl}")
        endif()
    endforeach()
    foreach(_ctl IN LISTS _controls)
        get_filename_component(_stem "${_ctl}" NAME_WE)

        # button.dil declares Button: the file name in CamelCase.
        string(REPLACE "_" ";" _parts "${_stem}")
        set(_name "")
        foreach(_part IN LISTS _parts)
            string(SUBSTRING "${_part}" 0 1 _first)
            string(SUBSTRING "${_part}" 1 -1 _rest)
            string(TOUPPER "${_first}" _first)
            set(_name "${_name}${_first}${_rest}")
        endforeach()

        set(_shadowed FALSE)
        foreach(_dil IN LISTS ARGN)
            file(STRINGS "${_dil}" _hit REGEX "^(global[ \t]+)?${_name}[ \t]*[:{]")
            if(_hit)
                set(_shadowed TRUE)
            endif()
        endforeach()

        if(NOT _shadowed)
            list(APPEND _use "${_ctl}")
        endif()
    endforeach()
    set(${out_var} "${_use}" PARENT_SCOPE)
endfunction()

# ---------------------------------------------------------------------------
# The fonts under FONTS: what the app bundles, where each is packed, and the
# table that registers them before the first frame.
#
# Each item is a font file or a directory of them (.ttf, .otf, .ttc), with an
# optional "=<family>" after it for a file whose own family name is not the one
# the screens use -- `ui/fonts/fa-solid-900.otf=fa-solid`. Every font is packed
# as assets/fonts/<file name>; two different files with one name are an error.
#
# GLYPHS after an item marks its fonts to be cut down to the characters the
# app's sources write (dilc --subset-font, dil/compiler/dil_font_subset.h): for
# icon fonts, of which an app draws a few dozen glyphs out of thousands. Such a
# font is packed from <subset_dir>/<file name>, which the caller has dilc
# write at build time; <subsets_var> gets "<font>|<cut>|<ligatures>" for each.
# With no <subset_dir> (the preview) GLYPHS is passed over and the fonts stay
# whole. LIGATURES after GLYPHS keeps the ligatures of what is kept too (dilc
# --subset-font --ligatures), for a font drawn by ligature: Material Icons'
# "home". Not for Font Awesome, which has one for every icon's name, so all of
# them would be kept.
#
# Writes <manifest>, "fonts/<name><TAB><file>" a line in the format build.ps1
# packs every *.dil.assets by, and <table>, the C++ that hands the list to
# dil::add_bundled_fonts() from a static initialiser. Both are rewritten only
# when what they say changes, so a configure that changes nothing rebuilds
# nothing. <files_var> gets the font files.
# ---------------------------------------------------------------------------

function(_dil_fonts manifest table files_var subset_dir subsets_var)
    # One entry a font in each list; a family is kept as "f:<family>" so that
    # none is an empty list element.
    set(_names "")
    set(_files "")
    set(_fams "")
    set(_cut "")
    set(_last "")    # the indices the item before GLYPHS gave
    set(_glyphs "")  # ...and the ones GLYPHS just marked, for LIGATURES
    foreach(_item IN LISTS ARGN)
        if(_item STREQUAL "GLYPHS")
            if(NOT _last)
                message(FATAL_ERROR
                    "FONTS: GLYPHS follows the font it is about, as in FONTS ui/fonts/fa-solid.otf GLYPHS")
            endif()
            foreach(_i IN LISTS _last)
                list(REMOVE_AT _cut ${_i})
                list(INSERT _cut ${_i} 1)
            endforeach()
            set(_glyphs "${_last}")
            set(_last "")
            continue()
        endif()
        if(_item STREQUAL "LIGATURES")
            if(NOT _glyphs)
                message(FATAL_ERROR
                    "FONTS: LIGATURES follows GLYPHS, as in FONTS ui/fonts/material-icons.ttf GLYPHS LIGATURES")
            endif()
            foreach(_i IN LISTS _glyphs)
                list(REMOVE_AT _cut ${_i})
                list(INSERT _cut ${_i} 2)
            endforeach()
            set(_glyphs "")
            continue()
        endif()
        set(_glyphs "")
        set(_family "")
        set(_path "${_item}")
        # "<path>=<family>". The family is after the last '=' and holds no
        # slash, so a drive letter or a directory with '=' in it stays whole.
        if(_item MATCHES "^(.+)=([^=/\\\\]+)$")
            set(_path   "${CMAKE_MATCH_1}")
            set(_family "${CMAKE_MATCH_2}")
        endif()
        get_filename_component(_abs "${_path}" ABSOLUTE)
        if(IS_DIRECTORY "${_abs}")
            file(GLOB_RECURSE _found "${_abs}/*.ttf" "${_abs}/*.otf" "${_abs}/*.ttc"
                                     "${_abs}/*.TTF" "${_abs}/*.OTF" "${_abs}/*.TTC")
            list(SORT _found)
            if(NOT _found)
                message(FATAL_ERROR "FONTS: ${_path} has no .ttf, .otf or .ttc in it")
            endif()
        elseif(EXISTS "${_abs}")
            set(_found "${_abs}")
        else()
            message(FATAL_ERROR "FONTS: ${_path} does not exist")
        endif()

        set(_last "")
        foreach(_file IN LISTS _found)
            get_filename_component(_name "${_file}" NAME)
            list(FIND _names "${_name}" _at)
            if(NOT _at EQUAL -1)
                list(GET _files ${_at} _other)
                if(NOT _other STREQUAL _file)
                    message(FATAL_ERROR
                        "FONTS: ${_file} and ${_other} would both be packed as fonts/${_name}")
                endif()
                list(APPEND _last ${_at})
                continue()
            endif()
            list(LENGTH _names _i)
            list(APPEND _last ${_i})
            list(APPEND _names "${_name}")
            list(APPEND _files "${_file}")
            list(APPEND _fams "f:${_family}")
            list(APPEND _cut 0)
        endforeach()
    endforeach()

    set(_lines "")
    set(_rows "")
    set(_subsets "")
    list(LENGTH _names _count)
    if(_count GREATER 0)
        math(EXPR _end "${_count} - 1")
        foreach(_i RANGE ${_end})
            list(GET _names ${_i} _name)
            list(GET _files ${_i} _file)
            list(GET _fams ${_i} _family)
            list(GET _cut ${_i} _c)
            string(SUBSTRING "${_family}" 2 -1 _family)
            set(_packed "${_file}")
            if(_c AND subset_dir)
                set(_packed "${subset_dir}/${_name}")
                set(_lig 0)
                if(_c EQUAL 2)
                    set(_lig 1)
                endif()
                list(APPEND _subsets "${_file}|${_packed}|${_lig}")
            endif()
            list(APPEND _lines "fonts/${_name}\t${_packed}")
            string(REPLACE "\"" "\\\"" _fam_c "${_family}")
            string(APPEND _rows "    { \"fonts/${_name}\", DIL_FONT_FILE(\"${_packed}\"), \"${_fam_c}\" },\n")
        endforeach()
    endif()
    string(REPLACE ";" "\n" _text "${_lines}")
    file(WRITE "${manifest}.tmp" "${_text}\n")
    configure_file("${manifest}.tmp" "${manifest}" COPYONLY)

    set(_cpp "// Generated by dil/CMakeLists.txt from FONTS. Do not edit.\n")
    string(APPEND _cpp "//\n// The fonts the app bundles, handed to the runtime before main() runs; the\n")
    string(APPEND _cpp "// host registers them before the first frame (dil::load_bundled_fonts()).\n\n")
    string(APPEND _cpp "#include \"dil/runtime/dil.h\"\n\n")
    string(APPEND _cpp "// Where a font is on the machine that built the app: what the preview reads.\n")
    string(APPEND _cpp "// Not carried into an APK, which has the packed copy.\n")
    string(APPEND _cpp "#if defined(__ANDROID__) || defined(DIL_SHIPPING_ASSETS)\n#define DIL_FONT_FILE(p) nullptr\n#else\n#define DIL_FONT_FILE(p) p\n#endif\n\n")
    string(APPEND _cpp "namespace {\n\nconst dil::BundledFont kFonts[] = {\n${_rows}};\n\n")
    string(APPEND _cpp "struct Register\n{\n    Register() { dil::add_bundled_fonts(kFonts, (int)(sizeof(kFonts) / sizeof(kFonts[0]))); }\n};\n\n")
    string(APPEND _cpp "Register g_register;\n\n} // namespace\n")
    file(WRITE "${table}.tmp" "${_cpp}")
    configure_file("${table}.tmp" "${table}" COPYONLY)

    set(${files_var} "${_files}" PARENT_SCOPE)
    set(${subsets_var} "${_subsets}" PARENT_SCOPE)
endfunction()

# ---------------------------------------------------------------------------
# The SVGs under ICONS: which there are and what the app calls them.
#
# Writes <manifest>, one "name<TAB>file" line for every .svg under each
# directory, where the name is the file's path relative to the .dil above it --
# what `source: "icons/add.svg"` asks for -- and returns the files in
# <files_var>, for whatever should be rebuilt when one changes.
# ---------------------------------------------------------------------------

function(_dil_icon_manifest manifest files_var all_dil)
    set(_lines "")
    set(_files "")
    foreach(_dir IN LISTS ARGN)
        get_filename_component(_dir_abs "${_dir}" ABSOLUTE)
        if(NOT IS_DIRECTORY "${_dir_abs}")
            message(FATAL_ERROR "ICONS ${_dir} is not a directory")
        endif()

        file(GLOB_RECURSE _found "${_dir_abs}/*.svg")
        foreach(_file IN LISTS _found)
            set(_packed "")
            foreach(_dil IN LISTS all_dil)
                get_filename_component(_dil_dir "${_dil}" DIRECTORY)
                string(FIND "${_file}" "${_dil_dir}/" _at)
                if(_at EQUAL 0)
                    file(RELATIVE_PATH _packed "${_dil_dir}" "${_file}")
                    break()
                endif()
            endforeach()
            if(NOT _packed)
                message(FATAL_ERROR
                    "ICONS: ${_file} is not under the directory of any .dil, "
                    "so there is no path the app could ask for it by")
            endif()
            list(APPEND _lines "${_packed}\t${_file}")
            list(APPEND _files "${_file}")
        endforeach()
    endforeach()

    string(REPLACE ";" "\n" _text "${_lines}")
    file(WRITE "${manifest}" "${_text}\n")
    set(${files_var} "${_files}" PARENT_SCOPE)
endfunction()

# ---------------------------------------------------------------------------
# dil_add_ui(<target> <file.dil>... [NAMESPACE <ns>] [EMIT_TO <dir>]
#            [MAX_LAYOUT_PASSES <n>] [ASSETS <dir>...] [ICONS <dir>...]
#            [FONTS <file|dir>[=<family>] [GLYPHS [LIGATURES]]...] [COLORS argb] [STYLE <style>] [REGEX]
#            [REQUESTS <file.req>...] [REQUEST_NAMESPACE <ns>]
#            [QUERIES <file.qry>...] [QUERY_NAMESPACE <ns>]
#            [ROUTES <file.nav>...])
#
# ROUTES names the .nav files the app declares its routes in:
# each is lowered to a global in the UI's namespace -- <stem>.nav.h and .cpp,
# its typed route functions, `current`, the link matcher -- and every .dil is
# compiled against them, so `Nav.book(42)` and a `Navigator { routes: Nav }`
# are checked where they are written. DIL_LINKS (dil_app LINKS) gives the
# matcher its prefixes. An app with no ROUTES gets none of it.
#
# QUERIES is REQUESTS for a `Query { query: "recentPosts" }`: the same .qry files
# the app declares its queries in (dil_add_queries()), so that dilc can check the
# id, the property names and what a handler reads of `result` where they are
# written. QUERY_NAMESPACE is the one those classes went into, `qry` by default.
#
# REGEX tells dilc the app links the regular-expression engine (dil_add_regex()),
# so RegExp() may take a pattern made while running.
#
# REQUESTS names the same .req files the app declares its requests in, so that
# a screen holding a `Request { request: "person" }` can be checked where it is
# written: dilc resolves the id, the field names and the result against them
# and the generated screen calls the class the .req compiled into. Nothing is
# generated twice -- the .req's own code comes from dil_add_requests() -- and
# dil_android_app(... REQUESTS ...) fills both in. REQUEST_NAMESPACE is the
# namespace those classes went into, `req` by default, and has to match the one
# dil_add_requests() was given.
#
# STYLE picks the look of the controls DIL ships with: `material` (the default),
# `simple`, `material2` (Material 2), `materialp` (Material 2's colours, pill
# buttons and 28 dp dialogs), `fluent` (Windows 11's look, following the system's accent and
# dark mode), `cupertino` (iOS's look, following the system's dark mode) or
# `materialyou` (Material 3 Expressive, coloured from the phone's wallpaper or a
# seed colour, following the system's dark mode).
# It is chosen at build time: only that style's controls are
# generated and linked. Light and dark, and the colours, change while running
# through the Theme global.
#
# MAX_LAYOUT_PASSES caps how many layout passes a chain of bindings may need
# (dilc defaults to 3); going over is a compile error that prints the chain.
#
# ASSETS names directories to pack into the app whole. A picture whose source is
# a literal needs no help -- dilc reads it, embeds it, and lists it for the
# build to pack -- but one whose source is worked out while running is a string
# nobody can see at compile time, so the file it names has to be packed because
# somebody said so. Each directory must sit under the directory of one of the
# .dil files, and its files are packed at their path relative to that: with
# ui/main_screen.dil and ASSETS ui/images, ui/images/dot_on.png is packed as
# assets/images/dot_on.png, which is exactly what `source: "images/dot_on.png"`
# asks for, on the device and in the preview alike.
#
# ICONS is ASSETS for SVGs. An SVG is not packed: dilc compiles it to the paths
# it draws (dil/runtime/dil_vicon.h) and the binary carries those, so every .svg
# under these directories becomes data in one generated file and is found by
# the name it would have had as an asset -- ui/icons/add.svg is "icons/add.svg".
# A literal `Image { source: "icons/add.svg" }` needs no help and is compiled
# where it is written; ICONS is for the name that is worked out while running
# (`Style.icon("add")`), and for a control's `icon.source`.
#
# FONTS names the faces the app ships, registered
# before the first frame, so a screen names one by family -- `font.family:
# "Open Sans"` -- with no FontLoader, and main.cpp can make one the app font
# (dil::font::set_app_font) before run(). Files or directories of .ttf, .otf
# and .ttc, each packed uncompressed as assets/fonts/<file name> (read in place
# from the APK, never inflated), and registered under the family, weight and
# slant the file gives -- or under the family written after it:
#
#     FONTS ui/fonts/opensans.ttf ui/fonts/fa-solid-900.otf=fa-solid
#
# GLYPHS after a font cuts it, at build time, to the characters the app's .dil
# files write ("\uf007", String.fromCharCode(0xf007), the character itself),
# and printable ASCII, which an icon font maps too ("+" is Font Awesome's plus):
# for an icon font, whose 1 MB holds thousands of icons of which an app draws a
# few dozen. Not for a text font, whose characters come from data.
#
#     FONTS ui/fonts/opensans.ttf ui/fonts/fa-solid-900.otf GLYPHS
#
# GLYPHS LIGATURES also keeps the glyphs the font's ligatures make of those
# characters, for an icon font drawn by name (Material Icons' text: "home").
# Plain GLYPHS leaves the ligatures out: Font Awesome has one for every icon's
# name, and with them every icon would be kept.
#
# See _dil_fonts() for the details.
#
# COLORS argb reads a colour string with an alpha pair -- "#aarrggbb"
# and "#argb" -- in the app's own .dil files, for a ported app whose
# colours are written that way. Without it they are CSS's "#rrggbbaa" and
# "#rgba", which is what the controls DIL ships are written in, whichever the
# app picks.
#
# FONT_SIZES em draws a font size, as the em, rather than as DIL's
# height of the line: for a ported app, whose `font.pixelSize` and
# `font.pointSize` were measured that way, on a style other than material2
# (which always does). The style's own type sizes go through Theme.textSize(),
# so the controls look as they do without it.
# ---------------------------------------------------------------------------

function(dil_add_ui target)
    cmake_parse_arguments(ARG "REGEX" "NAMESPACE;EMIT_TO;MAX_LAYOUT_PASSES;STYLE;REQUEST_NAMESPACE;QUERY_NAMESPACE;COLORS;FONT_SIZES"
                              "ASSETS;ICONS;REQUESTS;QUERIES;FONTS;ROUTES" ${ARGN})

    if(NOT ARG_NAMESPACE)
        set(ARG_NAMESPACE "ui")
    endif()
    if(NOT ARG_STYLE)
        set(ARG_STYLE "${DIL_DEFAULT_STYLE}")
    endif()
    _dil_check_style("${ARG_STYLE}")

    if(NOT TARGET dil_support)
        _dil_define_support(${target})
    endif()

    set(_gen "${CMAKE_BINARY_DIR}/gen")
    set(_generated "")

    # A screen may hold a `Request`, naming a request by its id. dilc is given
    # the .req files when it compiles the .dil, so the element is checked --
    # and typed -- where it is written rather than on the device. The .req's
    # own code is written by dil_add_requests(); nothing is generated twice.
    set(_req_args "")
    set(_req_files "")
    set(_req_headers "")
    foreach(_req IN LISTS ARG_REQUESTS)
        get_filename_component(_one   "${_req}" ABSOLUTE)
        get_filename_component(_rstem "${_req}" NAME_WE)
        list(APPEND _req_files "${_one}")
        list(APPEND _req_args --requests "${_one}")
        list(APPEND _req_headers "${_gen}/${_rstem}.req.h")
    endforeach()
    if(_req_args)
        set(_rns "req")
        if(ARG_REQUEST_NAMESPACE)
            set(_rns "${ARG_REQUEST_NAMESPACE}")
        endif()
        list(APPEND _req_args --request-namespace "${_rns}")
    endif()

    # ...and a `Query`, the same way, against the .qry files.
    set(_qry_args "")
    set(_qry_files "")
    set(_qry_headers "")
    foreach(_qry IN LISTS ARG_QUERIES)
        get_filename_component(_one   "${_qry}" ABSOLUTE)
        get_filename_component(_qstem "${_qry}" NAME_WE)
        list(APPEND _qry_files "${_one}")
        list(APPEND _qry_args --queries "${_one}")
        list(APPEND _qry_headers "${_gen}/${_qstem}.qry.h")
    endforeach()
    if(_qry_args)
        set(_qns "qry")
        if(ARG_QUERY_NAMESPACE)
            set(_qns "${ARG_QUERY_NAMESPACE}")
        endif()
        list(APPEND _qry_args --query-namespace "${_qns}")
        # On Android's own engine the queries are checked against 3.22.
        if(DIL_SQLITE_MODE STREQUAL "system")
            list(APPEND _qry_args --sqlite android)
        endif()
    endif()

    # ...and the routes: each .nav is compiled here, into the
    # UI's namespace, and every .dil sees its global.
    set(_nav_args "")
    set(_nav_files "")
    set(_nav_generated "")
    set(_nav_links "")
    if(DIL_LINKS)
        string(REPLACE ";" "," _links_csv "${DIL_LINKS}")
        set(_nav_links --links "${_links_csv}")
    endif()
    foreach(_nav IN LISTS ARG_ROUTES)
        get_filename_component(_one   "${_nav}" ABSOLUTE)
        get_filename_component(_nstem "${_nav}" NAME_WE)
        list(APPEND _nav_files "${_one}")
        list(APPEND _nav_args --routes "${_one}")
        set(_nav_emit "")
        if(ARG_EMIT_TO)
            set(_nav_emit --emit-to "${ARG_EMIT_TO}")
        endif()
        add_custom_command(
            OUTPUT  "${_gen}/${_nstem}.nav.h" "${_gen}/${_nstem}.nav.cpp"
            COMMAND "${DILC_EXE}" "${_one}" -o "${_gen}" --namespace "${ARG_NAMESPACE}"
                    ${_nav_links} ${_nav_emit} ${DIL_DILC_DEBUG_ARGS}
            DEPENDS "${_one}" "${DILC_EXE}" dilc_host
            COMMENT "dilc ${_nstem}.nav"
            VERBATIM)
        list(APPEND _nav_generated "${_gen}/${_nstem}.nav.h" "${_gen}/${_nstem}.nav.cpp")
    endforeach()

    set(_all_dil "")
    foreach(_dil IN LISTS ARG_UNPARSED_ARGUMENTS)
        get_filename_component(_one "${_dil}" ABSOLUTE)
        list(APPEND _all_dil "${_one}")
    endforeach()

    # The shipped controls compile like any other .dil, after the app's own so
    # that a name the app declares is seen first.
    _dil_controls(_ctl_files "${ARG_STYLE}" ${_all_dil})
    # The opt-in elements (dil_audio.cmake): their .dil and dilc's --module.
    dil_audio_controls("${DIL_ROOT}" _audio_ctl _module_args)
    list(APPEND _ctl_files ${_audio_ctl})
    dil_inbound_controls("${DIL_ROOT}" _inbound_ctl _inbound_mod)
    list(APPEND _ctl_files ${_inbound_ctl})
    # SYSTEM_TRAY (dil_tray.cmake): SystemTrayIcon { }.
    dil_tray_controls("${DIL_ROOT}" _tray_ctl _tray_mod)
    list(APPEND _ctl_files ${_tray_ctl})
    list(APPEND _module_args ${_tray_mod})
    # TASKBAR_PROGRESS (dil_desktop_system.cmake): Dil.taskbarProgress.
    dil_desktop_system_controls("${DIL_ROOT}" _dsys_ctl _dsys_mod)
    list(APPEND _ctl_files ${_dsys_ctl})
    list(APPEND _module_args ${_dsys_mod})
    list(APPEND _module_args ${_inbound_mod})
    # ROUTES: the Navigator, opt-in in controls/nav.
    if(ARG_ROUTES)
        list(APPEND _ctl_files "${DIL_ROOT}/controls/nav/navigator.dil")
    endif()
    # DYNAMIC (dil_dynamic.cmake): Host { }, and the components a document may name.
    dil_dynamic_dilc_args(_dyn_mod)
    list(APPEND _module_args ${_dyn_mod})
    set(_sources ${ARG_UNPARSED_ARGUMENTS} ${_ctl_files})
    list(APPEND _all_dil ${_ctl_files})

    # The attached ToolTip: an app none of whose own files writes ToolTip.text,
    # .visible, .delay, .timeout, .show or .hide has no use for the shared tip
    # every window holds (application_window.dil, window.dil), and dilc leaves
    # those out (--no-tips): no ToolTip linked, about 7 KB on Windows. Read at
    # configure time, as the shadowing check below is; a file that gains its
    # first tip later gets a warning from dilc until CMake runs again.
    set(_tips_arg --no-tips)
    foreach(_dil IN LISTS ARG_UNPARSED_ARGUMENTS)
        get_filename_component(_dil "${_dil}" ABSOLUTE)
        if(_dil MATCHES "\\.dil$" AND EXISTS "${_dil}")
            file(STRINGS "${_dil}" _tip_hit LIMIT_COUNT 1
                 REGEX "^[ \t]*([^/ \t].*)?ToolTip\\.(text|visible|delay|timeout|show|hide)")
            if(_tip_hit)
                set(_tips_arg "")
                break()
            endif()
        endif()
    endforeach()

    foreach(_dil IN LISTS _sources)
        get_filename_component(_abs  "${_dil}" ABSOLUTE)
        get_filename_component(_name "${_dil}" NAME)
        # NAME_WE strips everything from the *first* dot, not the last
        # extension -- fine for "button.dil", wrong for a TestCase's
        # "counter.test.dil", which it would turn into
        # "counter", colliding with counter.dil's own stem and mismatching
        # dilc's own fs::path::stem(), which strips only ".dil". Stripping
        # just the trailing ".dil" here keeps both in agreement.
        string(REGEX REPLACE "\\.dil$" "" _stem "${_name}")

        set(_h   "${_gen}/${_stem}.dil.h")
        set(_cpp "${_gen}/${_stem}.dil.cpp")

        set(_extra --controls "${DIL_ROOT}/controls" --style "${ARG_STYLE}" ${_module_args})
        if(ARG_EMIT_TO)
            list(APPEND _extra --emit-to "${ARG_EMIT_TO}")
        endif()
        if(ARG_MAX_LAYOUT_PASSES)
            list(APPEND _extra --max-layout-passes "${ARG_MAX_LAYOUT_PASSES}")
        endif()
        if(ARG_REGEX)
            list(APPEND _extra --regex)
        endif()
        # Accessible.* kept only for an app that asked for it (dil_a11y.cmake).
        dil_a11y_dilc_args(_a11y_arg)
        list(APPEND _extra ${_a11y_arg})
        # The windows' shared tip only for an app that writes ToolTip.* (above).
        list(APPEND _extra ${_tips_arg})
        # The linter's rules beside the checks, for an app that asked (dil_lint.cmake).
        dil_lint_dilc_args(_lint_arg)
        list(APPEND _extra ${_lint_arg})
        # The picture formats a packed asset may be in (dil_image_formats.cmake).
        dil_image_formats_dilc_args(_imgf_arg)
        list(APPEND _extra ${_imgf_arg})
        if(ARG_COLORS STREQUAL "argb")
            list(APPEND _extra --argb-colors)
        endif()
        if(ARG_FONT_SIZES STREQUAL "em")
            list(APPEND _extra --em-font-sizes)
        endif()
        list(APPEND _extra ${_req_args} ${_qry_args} ${_nav_args})
        # A Windows build runs a ShaderEffect as HLSL: dilc translates the GLSL and
        # has fxc compile it.
        if(DIL_PLATFORM STREQUAL "windows" AND DIL_FXC)
            list(APPEND _extra --hlsl-fxc "${DIL_FXC}")
        endif()
        # A Linux build carries each ShaderEffect's SPIR-V for the Vulkan backend.
        if(DIL_PLATFORM STREQUAL "linux")
            list(APPEND _extra --spirv-embed)
        endif()
        # A Mac or iOS build carries each ShaderEffect's MSL for the Metal backend.
        if(DIL_PLATFORM STREQUAL "macos" OR DIL_PLATFORM STREQUAL "ios")
            list(APPEND _extra --msl-embed)
        endif()

        add_custom_command(
            OUTPUT  "${_h}" "${_cpp}"
            COMMAND "${DILC_EXE}" "${_abs}" -o "${_gen}"
                    --namespace "${ARG_NAMESPACE}" ${_extra} ${DIL_DILC_DEBUG_ARGS}
            # "${DILC_EXE}", the file, as well as the target: naming only the
            # target orders the builds but never re-runs codegen when dilc
            # itself changes. Every .dil in the UI, because one may `import`
            # another and dilc reads what it imports; and every .req, because a
            # Request element is resolved against them.
            DEPENDS "${_abs}" ${_all_dil} ${_req_files} ${_qry_files} ${_nav_files} "${DILC_EXE}" dilc_host
            COMMENT "dilc ${_name}"
            VERBATIM)

        list(APPEND _generated "${_h}" "${_cpp}")
    endforeach()

    list(APPEND _generated ${_nav_generated})

    # One .dil that imports another includes its generated header, and that
    # header is written by a different command. Saying so keeps a clean build
    # from compiling one before the other has been generated.
    set(_headers ${_req_headers} ${_qry_headers})
    foreach(_f IN LISTS _generated)
        if(_f MATCHES "\\.h$")
            list(APPEND _headers "${_f}")
        endif()
    endforeach()
    foreach(_f IN LISTS _generated)
        if(_f MATCHES "\\.cpp$")
            set_source_files_properties("${_f}" PROPERTIES OBJECT_DEPENDS "${_headers}")
        endif()
    endforeach()

    # ASSETS, as one more manifest in the same format dilc writes, so the
    # packaging step has a single kind of file to read. Globbed at configure
    # time: adding a picture to one of these directories means re-running CMake,
    # which the build does anyway whenever a CMakeLists changes.
    if(ARG_ASSETS)
        set(_extra_lines "")
        foreach(_dir IN LISTS ARG_ASSETS)
            get_filename_component(_dir_abs "${_dir}" ABSOLUTE)
            if(NOT IS_DIRECTORY "${_dir_abs}")
                message(FATAL_ERROR "dil_add_ui: ASSETS ${_dir} is not a directory")
            endif()

            file(GLOB_RECURSE _found "${_dir_abs}/*")
            foreach(_file IN LISTS _found)
                # Which .dil this file is relative to, and so what the device
                # will call it.
                set(_packed "")
                foreach(_dil IN LISTS _all_dil)
                    get_filename_component(_dil_dir "${_dil}" DIRECTORY)
                    string(FIND "${_file}" "${_dil_dir}/" _at)
                    if(_at EQUAL 0)
                        file(RELATIVE_PATH _packed "${_dil_dir}" "${_file}")
                        break()
                    endif()
                endforeach()
                if(NOT _packed)
                    message(FATAL_ERROR
                        "dil_add_ui: ${_file} is not under the directory of any .dil, "
                        "so there is no path the app could ask for it by")
                endif()
                list(APPEND _extra_lines "${_packed}\t${_file}")
            endforeach()
        endforeach()

        string(REPLACE ";" "\n" _extra_text "${_extra_lines}")
        file(WRITE "${_gen}/cmake_assets.dil.assets" "${_extra_text}\n")
    endif()

    # ICONS: one manifest, and one generated file holding every icon and what
    # registers them. Only an app that names ICONS gets it, and only that file
    # names the painter, so the painter is linked by nothing else.
    if(ARG_ICONS)
        _dil_icon_manifest("${_gen}/cmake_icons.dil.icons" _icon_files "${_all_dil}" ${ARG_ICONS})
        add_custom_command(
            OUTPUT  "${_gen}/dil_icons.cpp"
            COMMAND "${DILC_EXE}" --compile-icons "${_gen}/cmake_icons.dil.icons" -o "${_gen}"
            DEPENDS "${_gen}/cmake_icons.dil.icons" ${_icon_files} "${DILC_EXE}" dilc_host
            COMMENT "dilc icons"
            VERBATIM)
        list(APPEND _generated "${_gen}/dil_icons.cpp")
    endif()

    # FONTS: packed as one more *.dil.assets manifest, and registered by a
    # generated table compiled into the app itself -- a static initialiser in
    # the app's own objects, which no linker drops.
    if(ARG_FONTS)
        _dil_fonts("${_gen}/cmake_fonts.dil.assets" "${_gen}/dil_fonts.cpp" _font_files
                   "${_gen}/fonts" _font_cuts ${ARG_FONTS})
        list(APPEND _generated "${_gen}/dil_fonts.cpp")

        # The fonts marked GLYPHS, cut by dilc to the characters every .dil of
        # the app writes, the controls' included, whenever one of those changes.
        # Each cut is a source of the target (compiled as nothing) so the build
        # makes it; the platforms that pack assets themselves wait for it
        # through DIL_FONT_SUBSETS.
        if(_font_cuts)
            file(MAKE_DIRECTORY "${_gen}/fonts")
            string(REPLACE ";" "\n" _sources_text "${_all_dil}")
            file(WRITE "${_gen}/fonts/sources.txt.tmp" "${_sources_text}\n")
            configure_file("${_gen}/fonts/sources.txt.tmp" "${_gen}/fonts/sources.txt" COPYONLY)
            set(_cut_files "")
            foreach(_pair IN LISTS _font_cuts)
                string(REPLACE "|" ";" _pair "${_pair}")
                list(GET _pair 0 _font)
                list(GET _pair 1 _cut)
                list(GET _pair 2 _lig)
                set(_lig_arg "")
                if(_lig)
                    set(_lig_arg --ligatures)
                endif()
                add_custom_command(
                    OUTPUT  "${_cut}"
                    COMMAND "${DILC_EXE}" --subset-font "${_font}" "${_cut}" "${_gen}/fonts/sources.txt" ${_lig_arg}
                    DEPENDS "${_font}" "${_gen}/fonts/sources.txt" ${_all_dil} "${DILC_EXE}" dilc_host
                    COMMENT "dilc: cutting ${_font} to the characters the app writes"
                    VERBATIM)
                list(APPEND _cut_files "${_cut}")
            endforeach()
            target_sources(${target} PRIVATE ${_cut_files})
            set_source_files_properties(${_cut_files} PROPERTIES HEADER_FILE_ONLY TRUE GENERATED TRUE)
            set_property(TARGET ${target} APPEND PROPERTY DIL_FONT_SUBSETS ${_cut_files})
        endif()
    endif()

    # DYNAMIC: the primitives' table, registered from the app's own objects,
    # and the documents' JSON Schema (dil_dynamic.cmake).
    dil_dynamic_generate("${_gen}" "${DILC_EXE}" dilc_host _generated)

    # Only the generated code is compiled into the app itself; everything else
    # DIL needs on the device lives in dil_support.
    target_sources(${target} PRIVATE ${_generated})
    target_link_libraries(${target} PRIVATE dil_support)

    # ${_gen} for the generated header; DIL_INCLUDE_ROOT arrives as a PUBLIC
    # include directory of dil_support.
    target_include_directories(${target} PRIVATE "${_gen}")

    # The generated code needs C++17. This is a target-level requirement, not a
    # per-source one -- CXX_STANDARD is not a source property and setting it
    # there would silently do nothing.
    target_compile_features(${target} PRIVATE cxx_std_17)

    # A test run's projects share the controls' generated code, compiled once
    # per set of flags (dil/cmake/dil_shared_support.cmake); nothing unless
    # DIL_SHARED_SUPPORT_DIR. Only when no app file shadows a control and no
    # .req/.qry/.nav reaches dilc, which then writes them as every project does.
    # Every target says whether it could: the project's targets share one gen dir,
    # so they share their controls all or none (_dil_share_controls). Not for an
    # app on an installed DIL (DIL_SHARED_SUPPORT_BUILD): the controls' builds
    # are cmake-suite.ps1's to run, and an app keeps its own.
    if(DIL_SHARED_SUPPORT_DIR AND NOT DIL_SHARED_SUPPORT_BUILD)
        set(_ctl_ok FALSE)
        if(NOT _req_args AND NOT _qry_args AND NOT _nav_args AND NOT ARG_EMIT_TO)
            _dil_controls(_ctl_unshadowed "${ARG_STYLE}")
            _dil_controls(_ctl_kept "${ARG_STYLE}" ${ARG_UNPARSED_ARGUMENTS})
            list(LENGTH _ctl_unshadowed _n_all)
            list(LENGTH _ctl_kept _n_kept)
            if(_n_all EQUAL _n_kept)
                set(_ctl_ok TRUE)
            endif()
        endif()
        _dil_share_controls(${target} ${_ctl_ok} "${_gen}" "${ARG_NAMESPACE}" "${_ctl_files}" "${_extra};${DIL_DILC_DEBUG_ARGS}")
    endif()
endfunction()

# ---------------------------------------------------------------------------
# dil_add_requests(<target> <file.req>... [NAMESPACE <ns>] [EMIT_TO <dir>])
#
# The requests an app declares, compiled the way its screens are: dilc reads
# each .req and writes <gen>/<stem>.req.h and <stem>.req.cpp, which are added
# to the target. The app writes
#
#     #include "api.req.h"
#     req::GetPerson r;
#     r.set_Number("1224").send([](const req::GetPerson::Result& res) { ... });
#
# NAMESPACE is the namespace the classes go into, `req` by default. It is not
# the UI's namespace and there is no reason for the two to match.
#
# Nothing else changes: the generated code goes through dil::net, which
# dil_support already carries, and an app with no .req links none of the .req
# runtime.
# ---------------------------------------------------------------------------

function(dil_add_requests target)
    cmake_parse_arguments(ARG "DUMP_SECRETS" "NAMESPACE;EMIT_TO" "" ${ARGN})

    if(NOT ARG_NAMESPACE)
        set(ARG_NAMESPACE "req")
    endif()
    if(NOT ARG_UNPARSED_ARGUMENTS)
        message(FATAL_ERROR "dil_add_requests: at least one .req file is required")
    endif()

    # A .req needs dil_support for dil::net and the .req runtime. An app that
    # also calls dil_add_ui() has it already; one that does not gets it here.
    if(NOT TARGET dil_support)
        _dil_define_support(${target})
    endif()

    set(_gen "${CMAKE_BINARY_DIR}/gen")
    set(_generated "")
    set(_headers "")

    foreach(_req IN LISTS ARG_UNPARSED_ARGUMENTS)
        get_filename_component(_abs  "${_req}" ABSOLUTE)
        get_filename_component(_stem "${_req}" NAME_WE)
        get_filename_component(_name "${_req}" NAME)

        if(NOT _name MATCHES "\\.req$")
            message(FATAL_ERROR "dil_add_requests: ${_name} is not a .req file")
        endif()

        set(_extra "")
        if(ARG_EMIT_TO)
            list(APPEND _extra --emit-to "${ARG_EMIT_TO}")
        endif()
        if(ARG_DUMP_SECRETS)
            list(APPEND _extra --dump-secrets)
        endif()

        add_custom_command(
            OUTPUT  "${_gen}/${_stem}.req.h" "${_gen}/${_stem}.req.cpp"
            # ...and, beside them, the same requests as something a person can
            # run: <stem>.req.http for an editor's REST client and
            # <stem>.req.curl.sh for a shell. Byproducts, not outputs: nothing
            # compiles them, and a build that removes them does not rebuild.
            BYPRODUCTS "${_gen}/${_stem}.req.http" "${_gen}/${_stem}.req.curl.sh"
            COMMAND "${DILC_EXE}" "${_abs}" -o "${_gen}"
                    --namespace "${ARG_NAMESPACE}" ${_extra} ${DIL_DILC_DEBUG_ARGS}
            # The file, dilc itself and the target that builds it -- the same
            # three dil_add_ui() names, and for the same reasons.
            DEPENDS "${_abs}" "${DILC_EXE}" dilc_host
            COMMENT "dilc ${_name}"
            VERBATIM)

        list(APPEND _generated "${_gen}/${_stem}.req.h" "${_gen}/${_stem}.req.cpp")
        list(APPEND _headers   "${_gen}/${_stem}.req.h")
    endforeach()

    # The app's own .cpp files include the generated header, and it is written
    # by a custom command; saying so keeps a clean build from compiling one
    # before the other exists.
    foreach(_f IN LISTS _generated)
        if(_f MATCHES "\\.cpp$")
            set_source_files_properties("${_f}" PROPERTIES OBJECT_DEPENDS "${_headers}")
        endif()
    endforeach()

    target_sources(${target} PRIVATE ${_generated})
    target_link_libraries(${target} PRIVATE dil_support)
    target_include_directories(${target} PRIVATE "${_gen}")
    target_compile_features(${target} PRIVATE cxx_std_17)
endfunction()

# ---------------------------------------------------------------------------
# dil_add_queries(<target> <file.qry>... [NAMESPACE <ns>] [EMIT_TO <dir>])
#
# The queries an app runs over dil::sql, compiled the way its requests are:
# dilc reads each .qry, builds each Database's schema in a SQLite of its own,
# prepares every query against it, and writes <gen>/<stem>.qry.h and
# <stem>.qry.cpp, which are added to the target. The app writes
#
#     #include "posts.qry.h"
#     qry::library::migrate(db);
#     qry::PostsRepository::GetPost q;
#     q.set_postId(7).run(db);
#
# NAMESPACE is the namespace the classes go into, `qry` by default.
#
# Every file is compiled with every other named here as context (dilc's
# --with): a .qry sees every Database the app declares, and an id used twice
# across the files is an error at build time. The app therefore lists all of its
# .qry files in one call.
#
# The .qry needs dil::sql, so this links it (dil_add_sql()) if nothing has.
# ---------------------------------------------------------------------------

function(dil_add_queries target)
    cmake_parse_arguments(ARG "" "NAMESPACE;EMIT_TO" "" ${ARGN})

    if(NOT ARG_NAMESPACE)
        set(ARG_NAMESPACE "qry")
    endif()
    if(NOT ARG_UNPARSED_ARGUMENTS)
        message(FATAL_ERROR "dil_add_queries: at least one .qry file is required")
    endif()

    set(_gen "${CMAKE_BINARY_DIR}/gen")
    set(_generated "")
    set(_headers "")

    set(_all "")
    foreach(_qry IN LISTS ARG_UNPARSED_ARGUMENTS)
        get_filename_component(_abs "${_qry}" ABSOLUTE)
        list(APPEND _all "${_abs}")
    endforeach()

    foreach(_qry IN LISTS ARG_UNPARSED_ARGUMENTS)
        get_filename_component(_abs  "${_qry}" ABSOLUTE)
        get_filename_component(_stem "${_qry}" NAME_WE)
        get_filename_component(_name "${_qry}" NAME)

        if(NOT _name MATCHES "\\.qry$")
            message(FATAL_ERROR "dil_add_queries: ${_name} is not a .qry file")
        endif()

        set(_extra "")
        if(ARG_EMIT_TO)
            list(APPEND _extra --emit-to "${ARG_EMIT_TO}")
        endif()
        # An app on Android's own SQLite (dil_app's SQLITE system): checked
        # against 3.22, Android 9's, and its upserts written for it.
        if(DIL_SQLITE_MODE STREQUAL "system")
            list(APPEND _extra --sqlite android)
        endif()
        foreach(_other IN LISTS _all)
            if(NOT _other STREQUAL _abs)
                list(APPEND _extra --with "${_other}")
            endif()
        endforeach()

        # A .qry names other files too: a `source:` schema, compared with at
        # build time. Those are not known here, so a change to one is picked up
        # only when the .qry is touched -- as with a `tls ca` file in a .req.
        add_custom_command(
            OUTPUT  "${_gen}/${_stem}.qry.h" "${_gen}/${_stem}.qry.cpp"
            COMMAND "${DILC_EXE}" "${_abs}" -o "${_gen}"
                    --namespace "${ARG_NAMESPACE}" ${_extra} ${DIL_DILC_DEBUG_ARGS}
            # Every .qry, because each is compiled against the others'
            # Databases; and dilc itself and the target that builds it.
            DEPENDS ${_all} "${DILC_EXE}" dilc_host
            COMMENT "dilc ${_name}"
            VERBATIM)

        list(APPEND _generated "${_gen}/${_stem}.qry.h" "${_gen}/${_stem}.qry.cpp")
        list(APPEND _headers   "${_gen}/${_stem}.qry.h")
    endforeach()

    foreach(_f IN LISTS _generated)
        if(_f MATCHES "\\.cpp$")
            set_source_files_properties("${_f}" PROPERTIES OBJECT_DEPENDS "${_headers}")
        endif()
    endforeach()

    target_sources(${target} PRIVATE ${_generated})
    target_include_directories(${target} PRIVATE "${_gen}")
    target_compile_features(${target} PRIVATE cxx_std_17)
    dil_add_sql(${target})
endfunction()

# ---------------------------------------------------------------------------
# dil_add_preview(<file.dil>... [NAMESPACE <ns>] [FONT <file.ttf>] [FONTS <file|dir>...]
#                 [MAX_LAYOUT_PASSES <n>] [INCLUDES <dir>...] [HARNESS <cpp>...]
#                 [STYLE <style>] [SQL] [SQLITE bundled|system] [PDFIUM] [REGEX]
#                 [EXTERNAL_SUBDIRS <dir>...] [LIBS <target>...] [DEFINES <define>...])
#
# EXTERNAL_SUBDIRS/LIBS mirror dil_android_app()'s: the named directories are
# add_subdirectory()d into the preview's own (host-toolchain) build, and the
# named targets are linked into both dil-preview.exe and ui_reload.dll -- so a
# harness that calls into an in-tree engine gets it on the desktop too,
# compiled for the host rather than for Android. DEFINES mirrors
# dil_android_app()'s the same way, onto both of those targets.
#
# Builds dil-preview.exe for the host: the same runtime and the same generated
# C++ as the device build, in a window, for a simulated phone.
#
# Deliberately NOT part of the app's build. It is another host toolchain, another
# toolchain and a DLL nobody ships, and an Android build should not pay for
# any of it. It is built on demand:
#
#     cmake --build build/arm64-v8a --target preview
#     tools\preview.ps1            # the same thing, then runs it
#
# The .dil files are compiled again rather than shared with dil_add_ui(): those
# outputs are arm64 objects built with the app's flags, and two builds must not
# fight over one directory.
#
# A screen's `bind` expressions and `native` blocks name app code, which on the
# device comes from the app itself. The preview does not build the app, so each
# UI may have a harness beside it -- ui/main_screen.dil -> ui/main_screen.preview.cpp
# -- which is picked up without being listed. INCLUDES says where the headers
# those blocks include live.
# ---------------------------------------------------------------------------

function(dil_add_preview)
    # The opt-in text features (dil_text.cmake), as the nested project is told:
    # "|" separated, which ExternalProject turns back into a list.
    string(REPLACE ";" "|" _text_locales_arg  "${DIL_TEXT_LOCALES}")
    string(REPLACE ";" "|" _text_features_arg "${DIL_TEXT_FEATURES}")
    string(REPLACE ";" "|" _text_hyph_arg     "${DIL_TEXT_HYPHENATION}")
    cmake_parse_arguments(ARG "SQL;PDFIUM;REGEX;REGEX_UNICODE" "NAMESPACE;FONT;MAX_LAYOUT_PASSES;STYLE;REQUEST_NAMESPACE;QUERY_NAMESPACE;COLORS;FONT_SIZES;SQLITE"
                                "INCLUDES;HARNESS;REQUESTS;QUERIES;ROUTES;ICONS;FONTS;EXTERNAL_SUBDIRS;LIBS;DEFINES" ${ARGN})

    # A .qry needs dil::sql, so naming one is asking for it.
    if(ARG_QUERIES)
        set(ARG_SQL TRUE)
    endif()

    # dil::sql, built into dil_runtime.dll when the app asks for it. The
    # amalgamation is fetched here, at configure time, so the nested project
    # only ever finds it in place.
    # An app on Android's own SQLite (SQLITE system) previews on
    # 3.22.0, Android 9's, so that SQL the phone would refuse fails here too.
    set(_sql_args "")
    if(ARG_SQLITE STREQUAL "system")
        set(ARG_SQL TRUE)
    endif()
    if(ARG_SQL AND ARG_SQLITE STREQUAL "system")
        dil_sqlite_android_dir(_sqlite_dir)
        set(_sql_args -DDIL_SQL=ON -DDIL_SQLITE_SYSTEM=ON -DDIL_SQLITE_DIR=${_sqlite_dir})
    elseif(ARG_SQL)
        # OFF said, not left out: the nested build keeps what it was told before.
        dil_sqlite_dir(_sqlite_dir)
        set(_sql_args -DDIL_SQL=ON -DDIL_SQLITE_SYSTEM=OFF -DDIL_SQLITE_DIR=${_sqlite_dir})
    endif()

    # PDFium: same idea. DIL_PDFIUM=ON is all the nested project needs -- it
    # resolves win-x64 (what it always is: the preview only builds for the
    # Windows host) and fetches for itself, exactly as dil_add_pdfium() does
    # for the Android side below.
    set(_pdfium_args "")
    if(ARG_PDFIUM)
        set(_pdfium_args -DDIL_PDFIUM=ON)
    endif()

    if(NOT ARG_NAMESPACE)
        set(ARG_NAMESPACE "ui")
    endif()
    if(NOT ARG_STYLE)
        set(ARG_STYLE "${DIL_DEFAULT_STYLE}")
    endif()
    _dil_check_style("${ARG_STYLE}")

    # Where tools/dil-v3/pull-font.ps1 leaves the face it pulled off the device.
    # Missing is fine: the preview falls back to a Windows face and says so in
    # its title bar.
    if(NOT ARG_FONT)
        set(ARG_FONT "${DIL_INCLUDE_ROOT}/build/preview/Roboto-Regular.ttf")
        # An installed DIL version has no build/preview of its own: dil-use.cmake names the repository's.
        if(NOT EXISTS "${ARG_FONT}" AND DIL_PREVIEW_FONT_FALLBACK)
            set(ARG_FONT "${DIL_PREVIEW_FONT_FALLBACK}")
        endif()
    endif()

    set(_own "")
    foreach(_dil IN LISTS ARG_UNPARSED_ARGUMENTS)
        get_filename_component(_one "${_dil}" ABSOLUTE)
        list(APPEND _own "${_one}")
    endforeach()
    _dil_controls(_ctl_files "${ARG_STYLE}" ${_own})

    # The preview's own panel (dil/preview/panel.dil) uses the
    # same shipped controls, generated a second time under its own namespace
    # so it never shares a build-directory output with the app's UI's copies
    # (dilc names a control's header after the control, not the namespace).
    # It always takes the stock set: an app that replaces a control or a style
    # part (its own button_background.dil) drops the shipped one from
    # _ctl_files, and the panel, which knows nothing of the app's, would then
    # name a part nobody compiled for it.
    _dil_controls(_panel_ctl_files "${ARG_STYLE}")
    string(REPLACE ";" "|" _panel_controls_arg "${_panel_ctl_files}")
    # The app's opt-in elements (dil_audio.cmake), which the panel never uses.
    dil_audio_controls("${DIL_ROOT}" _audio_ctl _module_args)
    list(APPEND _ctl_files ${_audio_ctl})
    dil_inbound_controls("${DIL_ROOT}" _inbound_ctl _inbound_mod)
    list(APPEND _ctl_files ${_inbound_ctl})
    # SYSTEM_TRAY (dil_tray.cmake): SystemTrayIcon { }.
    dil_tray_controls("${DIL_ROOT}" _tray_ctl _tray_mod)
    list(APPEND _ctl_files ${_tray_ctl})
    list(APPEND _module_args ${_tray_mod})
    # TASKBAR_PROGRESS (dil_desktop_system.cmake): Dil.taskbarProgress.
    dil_desktop_system_controls("${DIL_ROOT}" _dsys_ctl _dsys_mod)
    list(APPEND _ctl_files ${_dsys_ctl})
    list(APPEND _module_args ${_dsys_mod})
    if(ARG_ROUTES)
        list(APPEND _ctl_files "${DIL_ROOT}/controls/nav/navigator.dil")
    endif()
    string(REPLACE ";" "|" _audio_features_arg "${DIL_AUDIO_FEATURES}")
    string(REPLACE ";" "|" _dyn_components_arg "${DIL_DYNAMIC_COMPONENTS}")

    set(_files "")
    set(_harness "${ARG_HARNESS}")
    foreach(_dil IN LISTS ARG_UNPARSED_ARGUMENTS ITEMS ${_ctl_files})
        get_filename_component(_abs "${_dil}" ABSOLUTE)
        list(APPEND _files "${_abs}")

        # <stem>.preview.cpp beside the .dil, if there is one.
        get_filename_component(_dir_of  "${_abs}" DIRECTORY)
        get_filename_component(_stem_of "${_abs}" NAME_WE)
        set(_beside "${_dir_of}/${_stem_of}.preview.cpp")
        if(EXISTS "${_beside}")
            list(APPEND _harness "${_beside}")
        endif()
    endforeach()

    if(NOT _files)
        message(FATAL_ERROR "dil_add_preview() needs at least one .dil file")
    endif()

    # A semicolon-separated list cannot travel through CMAKE_ARGS as one
    # argument; LIST_SEPARATOR says what to use instead, and ExternalProject
    # turns it back into a list on the other side.
    # Saving any of these is what starts a hot reload.
    set(_watch "${_files}")
    list(APPEND _watch ${_harness})

    # The .req files, compiled into the preview too, so a screen that fetches
    # fetches on the desktop as well -- through WinHTTP rather than through
    # Android's stack, but from the same declaration.
    set(_reqs "")
    foreach(_req IN LISTS ARG_REQUESTS)
        get_filename_component(_one "${_req}" ABSOLUTE)
        list(APPEND _reqs "${_one}")
        list(APPEND _watch "${_one}")
    endforeach()
    if(NOT ARG_REQUEST_NAMESPACE)
        set(ARG_REQUEST_NAMESPACE "req")
    endif()
    string(REPLACE ";" "|" _reqs_arg "${_reqs}")

    # The .qry files, compiled into the preview too: the same queries over the
    # same SQLite, built for the host.
    set(_qrys "")
    foreach(_qry IN LISTS ARG_QUERIES)
        get_filename_component(_one "${_qry}" ABSOLUTE)
        list(APPEND _qrys "${_one}")
        list(APPEND _watch "${_one}")
    endforeach()
    if(NOT ARG_QUERY_NAMESPACE)
        set(ARG_QUERY_NAMESPACE "qry")
    endif()
    string(REPLACE ";" "|" _qrys_arg "${_qrys}")

    # The .nav files, and the app's link prefixes their
    # matcher strips.
    set(_navs "")
    foreach(_nav IN LISTS ARG_ROUTES)
        get_filename_component(_one "${_nav}" ABSOLUTE)
        list(APPEND _navs "${_one}")
        list(APPEND _watch "${_one}")
    endforeach()
    string(REPLACE ";" "|" _navs_arg "${_navs}")
    string(REPLACE ";" "," _nav_links_arg "${DIL_LINKS}")

    # The icons, as the manifest the preview's own dilc run reads.
    set(_icons_manifest "")
    set(_icon_files_arg "")
    if(ARG_ICONS)
        set(_icons_manifest "${CMAKE_BINARY_DIR}/dil-preview/cmake_icons.dil.icons")
        _dil_icon_manifest("${_icons_manifest}" _icon_files "${_own}" ${ARG_ICONS})
        string(REPLACE ";" "|" _icon_files_arg "${_icon_files}")
        list(APPEND _watch ${_icon_files})
    endif()

    # The fonts the app bundles (FONTS), as the same generated table the app
    # compiles; the preview reads each from where it is on this machine.
    set(_fonts_table "")
    if(ARG_FONTS)
        set(_fonts_table "${CMAKE_BINARY_DIR}/dil-preview/dil_fonts.cpp")
        # Whole, GLYPHS or not: the preview reads each where it is.
        _dil_fonts("${CMAKE_BINARY_DIR}/dil-preview/cmake_fonts.list" "${_fonts_table}"
                   _font_files "" _font_cuts ${ARG_FONTS})
    endif()

    string(REPLACE ";" "|" _files_arg "${_files}")
    string(REPLACE ";" "|" _harness_arg "${_harness}")
    string(REPLACE ";" "|" _includes_arg "${ARG_INCLUDES}")
    string(REPLACE ";" "|" _watch_arg "${_watch}")

    # An external CMake project the app links (dil_android_app()'s
    # EXTERNAL_SUBDIRS/LIBS, mirrored here so the preview builds the same
    # engine against the host toolchain instead of the NDK's).
    set(_ext_subdirs "")
    foreach(_extdir IN LISTS ARG_EXTERNAL_SUBDIRS)
        get_filename_component(_one "${_extdir}" ABSOLUTE)
        list(APPEND _ext_subdirs "${_one}")
    endforeach()
    string(REPLACE ";" "|" _ext_subdirs_arg "${_ext_subdirs}")
    string(REPLACE ";" "|" _ext_libs_arg "${ARG_LIBS}")
    string(REPLACE ";" "|" _app_defines_arg "${ARG_DEFINES}")

    set(_dir "${CMAKE_BINARY_DIR}/dil-preview")

    # DIL_PREVIEW_DEBUG_INFO=ON (or the environment variable of that name): build the
    # preview unoptimised with a PDB, for stepping through it in a debugger
    # (zed/README.md). Off by default; the Release flags are otherwise untouched.
    set(_dbg_args "")
    if(DIL_PREVIEW_DEBUG_INFO OR "$ENV{DIL_PREVIEW_DEBUG_INFO}")
        set(_dbg_args "-DCMAKE_CXX_FLAGS_RELEASE=/Zi /Od /MD /DNDEBUG"
                      "-DCMAKE_EXE_LINKER_FLAGS_RELEASE=/DEBUG /INCREMENTAL:NO"
                      "-DCMAKE_SHARED_LINKER_FLAGS_RELEASE=/DEBUG /INCREMENTAL:NO")
    endif()

    # Windows builds it with the host compiler. Linux builds it against the sysroot
    # toolchain for this machine's architecture: the display layer's headers (Wayland, xkbcommon, EGL,
    # fontconfig) are the sysroot's, not the host's. The Mac builds it with Xcode's clang
    # through the Mac toolchain file, for this machine's architecture alone (nobody ships it, and one slice
    # links in half the time), optimised as the Windows one is: Ninja is single-config, and unoptimised the
    # device and the panel together draw a few frames a second on Apple's software GL.
    set(_pv_toolchain -DCMAKE_TOOLCHAIN_FILE=)
    set(_pv_exe "${_dir}/bin/dil-preview.exe")
    if(CMAKE_HOST_UNIX AND NOT CMAKE_HOST_APPLE)
        execute_process(COMMAND uname -m OUTPUT_VARIABLE _pv_arch OUTPUT_STRIP_TRAILING_WHITESPACE)
        set(_pv_toolchain -DCMAKE_TOOLCHAIN_FILE=${DIL_ROOT}/cmake/linux-clang.cmake -DDIL_LINUX_ARCH=${_pv_arch})
        set(_pv_exe "${_dir}/bin/dil-preview")
    elseif(CMAKE_HOST_APPLE)
        execute_process(COMMAND uname -m OUTPUT_VARIABLE _pv_arch OUTPUT_STRIP_TRAILING_WHITESPACE)
        set(_pv_toolchain -DCMAKE_TOOLCHAIN_FILE=${DIL_ROOT}/cmake/macos-clang.cmake -DDIL_MACOS_ARCHS=${_pv_arch}
                          -DCMAKE_BUILD_TYPE=Release)
        set(_pv_exe "${_dir}/bin/dil-preview")
    endif()

    ExternalProject_Add(dil_preview_host
        SOURCE_DIR       "${DIL_ROOT}/preview"
        PREFIX           "${_dir}"
        BINARY_DIR       "${_dir}/build"
        CMAKE_COMMAND    "${DIL_HOST_CMAKE}"
        CMAKE_GENERATOR  "${DIL_HOST_GENERATOR}"
        LIST_SEPARATOR   "|"
        # The file lists go through the initial-cache script ExternalProject
        # writes (-C), not the command line: an app with ~60 screens and ~70
        # C++ files passed them as -D arguments over Windows' 32,767-character
        # command-line limit, and the configure step died with "The system
        # cannot execute the specified program" (an app, stage A7).
        CMAKE_CACHE_ARGS -DDIL_UI_FILES:STRING=${_files_arg}
                         -DDIL_REQ_FILES:STRING=${_reqs_arg}
                         -DDIL_QRY_FILES:STRING=${_qrys_arg}
                         -DDIL_NAV_FILES:STRING=${_navs_arg}
                         -DDIL_NAV_LINKS:STRING=${_nav_links_arg}
                         -DDIL_ICON_FILES:STRING=${_icon_files_arg}
                         -DDIL_HARNESS_FILES:STRING=${_harness_arg}
                         -DDIL_EXTRA_INCLUDES:STRING=${_includes_arg}
                         -DDIL_WATCH_FILES:STRING=${_watch_arg}
                         -DDIL_EXTERNAL_SUBDIRS:STRING=${_ext_subdirs_arg}
                         -DDIL_EXTERNAL_LIBS:STRING=${_ext_libs_arg}
                         -DDIL_APP_DEFINES:STRING=${_app_defines_arg}
        CMAKE_ARGS       ${_pv_toolchain}
                         -DDIL_REPO_ROOT=${DIL_INCLUDE_ROOT}
                         -DDILC_EXE=${DILC_EXE}
                         -DDIL_ICONS_MANIFEST=${_icons_manifest}
                         -DDIL_FONTS_TABLE=${_fonts_table}
                         -DDIL_REQ_NAMESPACE=${ARG_REQUEST_NAMESPACE}
                         -DDIL_QRY_NAMESPACE=${ARG_QUERY_NAMESPACE}
                         -DDIL_NAMESPACE=${ARG_NAMESPACE}
                         -DDIL_MAX_LAYOUT_PASSES=${ARG_MAX_LAYOUT_PASSES}
                         -DDIL_REGEX=${ARG_REGEX}
                         -DDIL_REGEX_UNICODE=${ARG_REGEX_UNICODE}
                         -DDIL_TEXT_LOCALES=${_text_locales_arg}
                         -DDIL_TEXT_FEATURES=${_text_features_arg}
                         -DDIL_TEXT_HYPHENATION=${_text_hyph_arg}
                         -DDIL_AUDIO=${DIL_AUDIO}
                         -DDIL_AUDIO_FEATURES=${_audio_features_arg}
                         -DDIL_INBOUND=${DIL_INBOUND}
                         -DDIL_PROCESS=${DIL_PROCESS}
                         -DDIL_MEDIA=${DIL_MEDIA}
                         -DDIL_TRAY=${DIL_TRAY}
                         -DDIL_AUTOSTART=${DIL_AUTOSTART}
                         -DDIL_SYSVOLUME=${DIL_SYSVOLUME}
                         -DDIL_SYSSTATS=${DIL_SYSSTATS}
                         -DDIL_NOWPLAYING=${DIL_NOWPLAYING}
                         -DDIL_TASKBAR_PROGRESS=${DIL_TASKBAR_PROGRESS}
                         -DDIL_KEEPALIVE=${DIL_KEEPALIVE}
                         -DDIL_ACCESSIBILITY=${DIL_ACCESSIBILITY}
                         -DDIL_IMAGE_WEBP=${DIL_IMAGE_WEBP}
                         -DDIL_IMAGE_AVIF=${DIL_IMAGE_AVIF}
                         -DDIL_IMAGE_HEIC=${DIL_IMAGE_HEIC}
                         -DDIL_DYNAMIC=${DIL_DYNAMIC}
                         -DDIL_DYNAMIC_COMPONENTS=${_dyn_components_arg}
                         -DDIL_COLORS=${ARG_COLORS}
                         -DDIL_FONT_SIZES=${ARG_FONT_SIZES}
                         -DDIL_FONT_FILE=${ARG_FONT}
                         -DDIL_PREVIEW_SOURCE_ROOT=${DIL_INCLUDE_ROOT}
                         -DDIL_PREVIEW_OUTPUT_DIR=${_dir}/bin
                         -DDIL_CONTROLS_DIR=${DIL_ROOT}/controls
                         -DDIL_STYLE=${ARG_STYLE}
                         -DDIL_PANEL_CONTROLS=${_panel_controls_arg}
                         ${_sql_args}
                         ${_pdfium_args}
                         ${_dbg_args}
        BUILD_COMMAND   "${DIL_HOST_CMAKE}" --build <BINARY_DIR> --config Release
        INSTALL_COMMAND  ""
        BUILD_BYPRODUCTS "${_pv_exe}"
        BUILD_ALWAYS     1
        EXCLUDE_FROM_ALL TRUE
        DEPENDS          dilc_host
        USES_TERMINAL_BUILD 1)

    # The name to build. Nothing else depends on it, so the app's build is
    # exactly as fast as it was.
    if(NOT TARGET preview)
        add_custom_target(preview
            COMMENT "dil-preview -> ${_pv_exe}")
    endif()
    add_dependencies(preview dil_preview_host)
endfunction()

# ---------------------------------------------------------------------------
# dil_app(DIL <file.dil>... [SOURCES <file.cpp>...]
#                 [REQUESTS <file.req>...] [REQUEST_NAMESPACE <ns>]
#                 [QUERIES <file.qry>...] [QUERY_NAMESPACE <ns>]
#                 [NAMESPACE <ns>] [STYLE <style>] [ASSETS <dir>...] [ICONS <dir>...]
#                 [FONTS <file|dir>[=<family>] [GLYPHS [LIGATURES]]...] [COLORS argb] [FONT_SIZES em]
#                 [INCLUDES <dir>...] [PREVIEW_HARNESS <file.cpp>...]
#                 [MAX_LAYOUT_PASSES <n>] [SQL] [SQLITE bundled|system] [PDFIUM] [FILE_PROVIDER] [RESULT_ACTIVITY] [REGEX | REGEX_UNICODE]
#                 [SHARED_LIBS <file.so>...])
#
# A whole DIL app, from an app project's own CMakeLists.txt:
#
#     cmake_minimum_required(VERSION 3.22)
#     project(blank CXX C)
#     include(${CMAKE_CURRENT_SOURCE_DIR}/../../dil/CMakeLists.txt)
#     dil_app(SOURCES main.cpp DIL blank.dil)
#
# dil_app() dispatches on the toolchain: the same
# arguments build the app for Android (build.ps1) or for Windows
# (build.ps1 -Platform windows). dil_android_app() is the old name, kept as an
# alias. The keywords only one platform has (FILE_PROVIDER, RESULT_ACTIVITY,
# SHARED_LIBS on Android) are accepted and ignored on the other.
#
# On Android it makes the shared library NativeActivity loads (always `main`,
# which is what the manifest's android.app.lib_name says), adds the NDK's glue
# and DIL's host (dil/app/dil_app_android.cpp, which owns android_main and
# calls the app's dil_main()), sets the size-first flags and link options,
# compiles the .dil files, and sets the desktop preview up for the same files.
#
# The first DIL file is the app's screen -- the one run<>() is given and the one
# the preview opens first.
#
# REQUESTS names the .req files the app declares its requests in, compiled into
# `req::` (REQUEST_NAMESPACE changes that) and available to the preview as well
# as to the app. See dil_add_requests().
#
# QUERIES names the .qry files the app declares its queries in,
# compiled into `qry::` (QUERY_NAMESPACE changes that) and available to the
# preview as well as to the app. It implies SQL. See dil_add_queries().
#
# FONTS bundles fonts with the app, registered
# before the first frame on the device and in the preview alike: see
# dil_add_ui(). The app font -- is then one call in
# main.cpp, dil::font::set_app_font("Open Sans", 17).
#
# REGEX links the regular-expression parser and interpreter, in the app and in
# the preview, so RegExp() may take a pattern made while running -- a search
# box's text, say. Without it dilc refuses such a call; a pattern written out,
# /[0-9]+/ or RegExp("[0-9]+"), is compiled to C++ and needs no engine at all.
# REGEX_UNICODE is REGEX with Unicode's property tables (about 50 KB), so such a
# pattern may hold \p{...}; a pattern written out takes \p{...} without it.
#
# TEXT, LOCALES and HYPHENATION are the opt-in text features (the
# reference's "Complex text"; dil/cmake/dil_text.cmake): `TEXT bidi` the Unicode
# bidirectional algorithm, `TEXT shaping` HarfBuzz on top of it, `TEXT emoji` colour
# glyphs on top of that; `LOCALES de ar-EG` the CLDR number and date tables of those
# locales; `HYPHENATION en de` the hyphenation patterns of those languages. dil_app()
# takes the three out of its arguments, so they go to every platform's app and to the
# preview alike. An app that lists none links none of it.
#
# SQL links dil::sql (dil/sql/dil_sql.h) and the SQLite it is written over into
# the app, and into the preview. An app that does not say so links none of it,
# and none of it is built: the amalgamation is not even fetched. See
# dil/sql/dil_sql.cmake for where it comes from and how it is configured.
#
# SQLITE system (implies SQL) runs dil::sql on the phone's own
# SQLite through JNI instead, and links no SQLite: Android 9+ (a lower minSdk is
# a configure error), SQL held to 3.22 (dilc --sqlite android, and the preview
# on a pinned 3.22.0). SQLITE bundled is the default; desktop builds ignore it.
#
# PDFIUM fetches PDFium's prebuilt libpdfium.so for the ABI being built (once,
# at configure time -- dil/pdfium/dil_pdfium.cmake), links it, and packs it
# into lib/<abi>/ next to libmain.so, in the app and in the preview (pdfium.dll
# beside dil-preview.exe) alike.
#
# SHARED_LIBS packs any other prebuilt .so the app names directly into
# lib/<abi>/ the same way PDFIUM does -- for whatever a future app vendors
# that PDFIUM does not cover. Nothing links against these; an app that needs
# to call into one still does that itself (dlopen, or its own IMPORTED target).
#
# EXTERNAL_SUBDIRS add_subdirectory()s each directory named (its own
# CMakeLists.txt, built with the NDK toolchain this app is being built with --
# no fetching, no prebuilt binary, just another CMake project in the tree),
# and LIBS then target_link_libraries(PRIVATE) the named targets into `main`.
# For a project whose own CMakeLists.txt needs options set before it is added
# (a demo executable turned off, a data file path), point EXTERNAL_SUBDIRS at
# a small shim directory of your own that sets them and add_subdirectory()s
# the real one, rather than teaching this function every such project's flags.
# The same two names reach the preview -- see dil_add_preview() below.
#
# DEFINES compile definitions ("NAME" or "NAME=value") set on `main`, and
# mirrored onto the preview's dil-preview.exe/ui_reload.dll -- for a variant
# switch (EXTERNAL_SUBDIRS/LIBS linked only for one of them, say) that the
# app's own C++ (PREVIEW_HARNESS included) branches on with #if.
#
# FILE_PROVIDER compiles dil/support/android/dil/DilFileProvider.java (needs
# the same javac/d8/android.jar build.ps1 finds for the input method bridge)
# into gen/dil_provider.classes.dex, which build.ps1 packs as the APK's
# classes.dex. The <provider> and hasCode="true" are merged into a copy of the
# app's manifest at build time (dil_notify_work.cmake's manifest-fileprovider.xml),
# so the app's own manifest declares nothing for it. A screen that calls
# Clipboard.setImage/setFiles/setData turns it on by itself (below).
# Without a JDK the dex is not built and the option is silently a no-op,
# exactly as the input method bridge degrades when it cannot be built.
#
# RESULT_ACTIVITY adds dil/support/android/dil/DilResultActivity.java to that
# same classes.dex: the activity-result bridge behind dil::android::open_document(),
# create_document() and capture_photo() (dil_android.h). The app declares the
# <activity> -- see DilResultActivity.java's own comment. Without it those
# calls return false.
#
# NOTIFICATIONS, BACKGROUND_WORK, DOWNLOADS and PUSH (with PUSH_CONFIG
# <google-services.json>) are dil::notify, dil::work and dil::push. Each puts its Java in the same classes.dex and its manifest entries
# in gen/dil_manifest_additions.txt, which build.ps1 merges into a copy of the
# app's manifest -- unlike the two above, the app declares nothing. PUSH also
# fetches Firebase Messaging. See dil/cmake/dil_notify_work.cmake.
#
# DIL's host is compiled into the app rather than into dil_support because it
# uses the controls' Theme, which is generated into the app's own namespace; the
# namespace reaches it as DIL_UI_NS.
#
# VERSION_NAME / VERSION_CODE (default: project(... VERSION x.y.z) and
# dil_version_code() of it) become the APK's versionName / versionCode, applied by
# build.ps1 at link time; see dil/README.md "Versioning an app".
#
# The app's manifest is the app's own business: dil_android_app() never reads it.
# build.ps1 takes the package, the label and the permissions from
# <project>/AndroidManifest.xml; with no android:label there, the label is
# Manifest.json's name (dil/cmake/dil_manifest.cmake).
# ---------------------------------------------------------------------------

# dil_version_code(<out-var> <"major.minor[.patch]">) is in dil/cmake/dil_manifest.cmake.

function(_dil_app_android)
    cmake_parse_arguments(ARG "SQL;PDFIUM;FILE_PROVIDER;RESULT_ACTIVITY;REGEX;REGEX_UNICODE;NOTIFICATIONS;BACKGROUND_WORK;DOWNLOADS;PUSH;ALARMS" "NAMESPACE;STYLE;MAX_LAYOUT_PASSES;REQUEST_NAMESPACE;QUERY_NAMESPACE;COLORS;FONT_SIZES;VERSION_NAME;VERSION_CODE;PUSH_CONFIG;SQLITE"
                                "SOURCES;DIL;REQUESTS;QUERIES;ROUTES;ASSETS;ICONS;FONTS;INCLUDES;PREVIEW_HARNESS;SHARED_LIBS;EXTERNAL_SUBDIRS;LIBS;DEFINES" ${ARGN})

    # A .qry needs dil::sql, so naming one is asking for it.
    if(ARG_QUERIES)
        set(ARG_SQL TRUE)
    endif()

    # Which SQLite dil::sql runs on: the bundled amalgamation, or
    # `SQLITE system`, the phone's own through JNI -- Android 9+ only, and asking
    # for SQL by saying so. dil_add_sql(), dil_add_queries() and dil_add_ui()
    # (a screen's `Query` is checked as its .qry is) read DIL_SQLITE_MODE.
    if(NOT ARG_SQLITE)
        set(ARG_SQLITE "bundled")
    endif()
    dil_sqlite_mode_check("${ARG_SQLITE}" "dil_app()")
    set(DIL_SQLITE_MODE "${ARG_SQLITE}")
    if(ARG_SQLITE STREQUAL "system")
        set(ARG_SQL TRUE)
    endif()

    # Clipboard.setImage / setFiles and setData hand out content://
    # URIs: a screen that calls one gets the FileProvider, which dil_notify_work.cmake also merges into
    # the manifest. Read when CMake configures; a call added later is seen at the next configure.
    if(NOT ARG_FILE_PROVIDER)
        foreach(_dil IN LISTS ARG_DIL)
            get_filename_component(_dil_abs "${_dil}" ABSOLUTE)
            if(EXISTS "${_dil_abs}")
                file(STRINGS "${_dil_abs}" _clip_writes REGEX "Clipboard\\.set(Image|Files|Data)[ \t]*\\(")
                if(_clip_writes)
                    set(ARG_FILE_PROVIDER TRUE)
                    message(STATUS "dil_app(): ${_dil} writes to the clipboard: FileProvider on")
                    break()
                endif()
            endif()
        endforeach()
    endif()

    # Push brings notifications (a message may post one) and
    # background work (or run a task); downloads run in background work.
    _dil_notify_work_flags()

    if(NOT ANDROID)
        message(FATAL_ERROR
            "dil_app(): this is an Android build; configure with the NDK's "
            "android.toolchain.cmake (build.ps1 does).")
    endif()
    if(NOT ARG_DIL)
        message(FATAL_ERROR
            "dil_android_app(): DIL <file.dil>... is required, and the first one is the "
            "app's screen.")
    endif()
    if(NOT ARG_NAMESPACE)
        set(ARG_NAMESPACE "ui")
    endif()

    # VERSION_NAME / VERSION_CODE: written to gen/dil_version.txt for build.ps1, which
    # hands them to `aapt2 link --version-name/--version-code` (they override whatever
    # the manifest says, so the manifest need not carry them and cannot drift).
    # VERSION_NAME defaults to Manifest.json's version (and its version_code), then
    # to the project()'s VERSION; VERSION_CODE to dil_version_code() of the name.
    # None of them means no file and AndroidManifest.xml's own values (or none)
    # stand, as before (dil/cmake/dil_manifest.cmake).
    if(ARG_VERSION_NAME OR DIL_APP_VERSION OR PROJECT_VERSION)
        dil_manifest_version(ARG_VERSION_NAME ARG_VERSION_CODE "${DIL_APP_MANIFEST}")
        file(WRITE "${CMAKE_BINARY_DIR}/gen/dil_version.txt"
             "${ARG_VERSION_NAME}	${ARG_VERSION_CODE}
")
    endif()

    set(_target main)
    set(_glue   "${ANDROID_NDK}/sources/android/native_app_glue")

    # JNI_OnLoad, for Java that loads libmain.so itself (a JobService, the FCM
    # service): only with the flags that put such Java in the APK.
    set(_jni_src "")
    set(_exports_map "${DIL_ROOT}/app/dil_exports.map")
    if(ARG_BACKGROUND_WORK OR ARG_ALARMS OR DIL_KEEPALIVE)
        set(_jni_src "${DIL_ROOT}/app/dil_app_jni.cpp")
        set(_exports_map "${DIL_ROOT}/app/dil_exports_jni.map")
    endif()

    add_library(${_target} SHARED
        ${ARG_SOURCES}
        "${DIL_ROOT}/app/dil_app_android.cpp"
        ${_jni_src}
        "${_glue}/android_native_app_glue.c")

    target_include_directories(${_target} PRIVATE
        "${_glue}"
        "${CMAKE_CURRENT_SOURCE_DIR}")
    # INCLUDES, as the Windows target does (dil_windows.cmake): a generated header's
    # directory (an app's own version header, say) is named here and nowhere else.
    if(ARG_INCLUDES)
        target_include_directories(${_target} PRIVATE ${ARG_INCLUDES})
    endif()

    target_compile_options(${_target} PRIVATE ${DIL_SIZE_FLAGS})
    target_compile_definitions(${_target} PRIVATE DIL_UI_NS=${ARG_NAMESPACE} ${_dil_feature_defs})
    target_compile_features(${_target} PRIVATE cxx_std_17)

    # -fno-rtti / -fno-exceptions / -fno-threadsafe-statics are C++-only.
    set_source_files_properties("${_glue}/android_native_app_glue.c" PROPERTIES
        COMPILE_OPTIONS "${DIL_SIZE_FLAGS_C}")

    # Deliberately after the flags and definitions above: dil_support inherits
    # them from this target, so the DIL runtime is built to the same size
    # settings. Move this earlier and it silently does not get them.
    set(_ui_extra "")
    if(ARG_STYLE)
        list(APPEND _ui_extra STYLE ${ARG_STYLE})
    endif()
    if(ARG_MAX_LAYOUT_PASSES)
        list(APPEND _ui_extra MAX_LAYOUT_PASSES ${ARG_MAX_LAYOUT_PASSES})
    endif()
    if(ARG_ASSETS)
        list(APPEND _ui_extra ASSETS ${ARG_ASSETS})
    endif()
    if(ARG_ICONS)
        list(APPEND _ui_extra ICONS ${ARG_ICONS})
    endif()
    if(ARG_FONTS)
        list(APPEND _ui_extra FONTS ${ARG_FONTS})
    endif()
    if(ARG_COLORS)
        list(APPEND _ui_extra COLORS ${ARG_COLORS})
    endif()
    if(ARG_FONT_SIZES)
        list(APPEND _ui_extra FONT_SIZES ${ARG_FONT_SIZES})
    endif()
    # REGEX_UNICODE is REGEX with Unicode's property tables: \p{...} in a pattern
    # made while running.
    if(ARG_REGEX_UNICODE)
        set(ARG_REGEX ON)
    endif()
    if(ARG_REGEX)
        list(APPEND _ui_extra REGEX)
    endif()

    # The .req files go to the UI compile as well as to their own: a `Request`
    # element names one of their blocks, and dilc checks it where it is written.
    if(ARG_REQUESTS)
        list(APPEND _ui_extra REQUESTS ${ARG_REQUESTS})
        if(ARG_REQUEST_NAMESPACE)
            list(APPEND _ui_extra REQUEST_NAMESPACE ${ARG_REQUEST_NAMESPACE})
        endif()
    endif()

    # ...and the .qry files, for a `Query`.
    if(ARG_QUERIES)
        list(APPEND _ui_extra QUERIES ${ARG_QUERIES})
        if(ARG_QUERY_NAMESPACE)
            list(APPEND _ui_extra QUERY_NAMESPACE ${ARG_QUERY_NAMESPACE})
        endif()
    endif()
    # ...and the .nav files: the routes and the Navigator.
    if(ARG_ROUTES)
        list(APPEND _ui_extra ROUTES ${ARG_ROUTES})
    endif()

    dil_add_ui(${_target} ${ARG_DIL} NAMESPACE ${ARG_NAMESPACE} ${_ui_extra})

    # The requests the app declares, if it declares any. After dil_add_ui() so
    # that dil_support already exists with the app's flags inherited.
    if(ARG_REQUESTS)
        set(_req_ns "req")
        if(ARG_REQUEST_NAMESPACE)
            set(_req_ns "${ARG_REQUEST_NAMESPACE}")
        endif()
        dil_add_requests(${_target} ${ARG_REQUESTS} NAMESPACE ${_req_ns})
    endif()

    # SQLite and the wrapper, for the app that asked. Also after the flags are
    # set, for the same reason as dil_support.
    if(ARG_SQL)
        dil_add_sql(${_target})
    endif()

    # The queries the app declares, if it declares any: after dil_add_sql() so
    # that dil::sql already carries the app's flags.
    if(ARG_QUERIES)
        set(_qry_ns "qry")
        if(ARG_QUERY_NAMESPACE)
            set(_qry_ns "${ARG_QUERY_NAMESPACE}")
        endif()
        dil_add_queries(${_target} ${ARG_QUERIES} NAMESPACE ${_qry_ns})
    endif()

    # The regular-expression engine, for RegExp() over a pattern made while running.
    if(ARG_REGEX_UNICODE)
        dil_add_regex(${_target} UNICODE)
    elseif(ARG_REGEX)
        dil_add_regex(${_target})
    endif()

    # PDFium, and any other prebuilt .so the app names directly: one manifest,
    # "<name in the APK>\t<file on this machine>", for build.ps1's packaging
    # step to read -- the same idea as dil_add_ui()'s ASSETS manifest, and read
    # the same way (step 4 of build.ps1).
    set(_shared_libs "${ARG_SHARED_LIBS}")
    if(ARG_PDFIUM)
        dil_add_pdfium(${_target} _pdfium_so)
        list(APPEND _shared_libs "${_pdfium_so}")
    endif()
    # VIDEO: FFmpeg's lib<name>.so, opened by name at run time (D92 stage 4).
    dil_video_beside(_video_so)
    list(APPEND _shared_libs ${_video_so})
    # OCR: the models into the APK's assets as tessdata/<lang>.traineddata (build.ps1 packs every
    # gen/*.dil.assets), copied out at first use (dil_ocr_tesseract.cpp; D92 stage 4).
    dil_ocr_models(_ocr_models)
    if(_ocr_models)
        set(_ocr_lines "")
        foreach(_m IN LISTS _ocr_models)
            get_filename_component(_n "${_m}" NAME)
            string(APPEND _ocr_lines "tessdata/${_n}\t${_m}\n")
        endforeach()
        file(WRITE "${CMAKE_BINARY_DIR}/gen/dil_ocr.dil.assets" "${_ocr_lines}")
    endif()
    if(_shared_libs)
        set(_lib_lines "")
        foreach(_lib IN LISTS _shared_libs)
            get_filename_component(_lib_abs "${_lib}" ABSOLUTE)
            if(NOT EXISTS "${_lib_abs}")
                message(FATAL_ERROR "dil_android_app: SHARED_LIBS ${_lib} does not exist")
            endif()
            get_filename_component(_lib_name "${_lib_abs}" NAME)
            list(APPEND _lib_lines "${_lib_name}\t${_lib_abs}")
        endforeach()
        string(REPLACE ";" "\n" _lib_text "${_lib_lines}")
        file(WRITE "${CMAKE_BINARY_DIR}/gen/dil_shared_libs.txt" "${_lib_text}\n")
    endif()

    # An external CMake project (an engine, a codec, anything the app builds
    # from source rather than fetches), added and linked into `main`. Each
    # subdirectory gets its own binary dir under ext/<n> so two external
    # projects never collide even if both are named "build" internally.
    if(ARG_EXTERNAL_SUBDIRS)
        set(_ext_n 0)
        foreach(_extdir IN LISTS ARG_EXTERNAL_SUBDIRS)
            add_subdirectory("${_extdir}" "${CMAKE_BINARY_DIR}/ext/${_ext_n}")
            math(EXPR _ext_n "${_ext_n}+1")
        endforeach()
    endif()
    if(ARG_LIBS)
        target_link_libraries(${_target} PRIVATE ${ARG_LIBS})
    endif()
    if(ARG_DEFINES)
        target_compile_definitions(${_target} PRIVATE ${ARG_DEFINES})
    endif()

    # The FileProvider dex, when the app asked for it. Unlike the input method
    # bridge, this has to be a real classes.dex in the APK (a ContentProvider is
    # instantiated by the system from the manifest, before any native code
    # runs), so it is built here rather than embedded as bytes in libmain.so --
    # see DilFileProvider.java's own comment. build.ps1 packs it if it exists,
    # at the fixed path below, and does nothing when it does not.
    # RESULT_ACTIVITY (the activity-result bridge, F5) goes into the same
    # classes.dex, for the same reason: the system recreates it from the
    # manifest. The file keeps its old name, which build.ps1 looks for.
    set(_app_java "")
    if(ARG_FILE_PROVIDER)
        list(APPEND _app_java "${DIL_ROOT}/support/android/dil/DilFileProvider.java")
    endif()
    if(ARG_RESULT_ACTIVITY)
        list(APPEND _app_java "${DIL_ROOT}/support/android/dil/DilResultActivity.java")
    endif()
    # Each flag's Java and manifest entries, and with PUSH
    # Firebase's jars, manifests and resources (dil/cmake/dil_notify_work.cmake).
    set(_app_jars "")
    _dil_notify_work_android(_app_java _app_jars)
    # A stale file from an older build of the same directory (the dex under
    # its old name, or what a flag since dropped left) is never packed.
    file(REMOVE "${CMAKE_BINARY_DIR}/gen/dil_provider.classes.dex")
    if(NOT _app_java)
        file(REMOVE_RECURSE "${CMAKE_BINARY_DIR}/gen/dil_app_dex")
    endif()
    if(_app_java)
        if(DIL_JAVAC AND DIL_D8 AND DIL_ANDROID_JAR)
            set(_prov_work  "${CMAKE_BINARY_DIR}/dil_provider")
            set(_prov_dir   "${CMAKE_BINARY_DIR}/gen/dil_app_dex")
            set(_prov_stamp "${_prov_work}/dex.stamp")
            set(_javac_cp "")
            set(_jars_arg "")
            if(_app_jars)
                # One argument, ';'-separated as javac on Windows wants it.
                list(JOIN _app_jars "$<SEMICOLON>" _cp_joined)
                set(_javac_cp -classpath "${_cp_joined}")
                list(JOIN _app_jars "|" _jars_arg)
            endif()
            add_custom_command(
                OUTPUT  "${_prov_stamp}"
                COMMAND "${CMAKE_COMMAND}" -E remove_directory "${_prov_work}/classes"
                COMMAND "${CMAKE_COMMAND}" -E make_directory "${_prov_work}/classes"
                COMMAND "${DIL_JAVAC}" -source 8 -target 8 -Xlint:-options -nowarn -encoding UTF-8
                        -bootclasspath "${DIL_ANDROID_JAR}" ${_javac_cp} -d "${_prov_work}/classes" ${_app_java}
                COMMAND "${CMAKE_COMMAND}" "-DCLASSES=${_prov_work}/classes" "-DJARS=${_jars_arg}"
                        "-DD8=${DIL_D8}" "-DJAR=${DIL_ANDROID_JAR}" "-DWORK=${_prov_work}"
                        "-DDEXDIR=${_prov_dir}" -P "${DIL_ROOT}/support/android/app_dex.cmake"
                COMMAND "${CMAKE_COMMAND}" -E touch "${_prov_stamp}"
                DEPENDS ${_app_java} ${_app_jars} "${DIL_ROOT}/support/android/app_dex.cmake"
                COMMENT "DIL: the APK's classes.dex"
                VERBATIM)
            add_custom_target(dil_provider_dex DEPENDS "${_prov_stamp}")
            add_dependencies(${_target} dil_provider_dex)
        else()
            message(WARNING
                "dil_android_app(): a flag asked for Java in the APK (FILE_PROVIDER, "
                "RESULT_ACTIVITY, NOTIFICATIONS, BACKGROUND_WORK, DOWNLOADS or PUSH), but no "
                "JDK was found (set JAVA_HOME); the app will ship with no classes.dex and "
                "what its manifest names will not resolve.")
        endif()
    endif()

    # dil/app/dil_app_android.cpp includes the generated theme.dil.h, which the
    # codegen above writes. Saying so keeps a clean build from compiling the
    # host before the header exists.
    set_source_files_properties("${DIL_ROOT}/app/dil_app_android.cpp" PROPERTIES
        OBJECT_DEPENDS "${CMAKE_BINARY_DIR}/gen/theme.dil.h")

    # The same screens on the desktop. Not part of this build -- see
    # dil_add_preview() -- so it costs an Android build nothing:
    #
    #     cmake --build <build dir> --target preview
    set(_pv_extra "")
    if(ARG_STYLE)
        list(APPEND _pv_extra STYLE ${ARG_STYLE})
    endif()
    if(ARG_MAX_LAYOUT_PASSES)
        list(APPEND _pv_extra MAX_LAYOUT_PASSES ${ARG_MAX_LAYOUT_PASSES})
    endif()
    # The app's own root, so a native block's #include "src/foo.h" (relative
    # to the app, the same convention main.cpp itself can rely on) resolves
    # in the preview the same way it does in the Android target's own
    # target_include_directories(main ...) above -- dil_add_preview()'s
    # target otherwise only sees dil/preview itself, the gen dirs and
    # whatever INCLUDES explicitly lists.
    list(APPEND _pv_extra INCLUDES ${CMAKE_CURRENT_SOURCE_DIR})
    if(ARG_INCLUDES)
        list(APPEND _pv_extra INCLUDES ${ARG_INCLUDES})
    endif()
    if(ARG_ICONS)
        list(APPEND _pv_extra ICONS ${ARG_ICONS})
    endif()
    if(ARG_FONTS)
        list(APPEND _pv_extra FONTS ${ARG_FONTS})
    endif()
    if(ARG_COLORS)
        list(APPEND _pv_extra COLORS ${ARG_COLORS})
    endif()
    if(ARG_FONT_SIZES)
        list(APPEND _pv_extra FONT_SIZES ${ARG_FONT_SIZES})
    endif()
    if(ARG_PREVIEW_HARNESS)
        list(APPEND _pv_extra HARNESS ${ARG_PREVIEW_HARNESS})
    endif()
    if(ARG_REQUESTS)
        list(APPEND _pv_extra REQUESTS ${ARG_REQUESTS})
        if(ARG_REQUEST_NAMESPACE)
            list(APPEND _pv_extra REQUEST_NAMESPACE ${ARG_REQUEST_NAMESPACE})
        endif()
    endif()

    if(ARG_QUERIES)
        list(APPEND _pv_extra QUERIES ${ARG_QUERIES})
        if(ARG_QUERY_NAMESPACE)
            list(APPEND _pv_extra QUERY_NAMESPACE ${ARG_QUERY_NAMESPACE})
        endif()
    endif()
    if(ARG_ROUTES)
        list(APPEND _pv_extra ROUTES ${ARG_ROUTES})
    endif()
    if(ARG_SQL)
        list(APPEND _pv_extra SQL SQLITE ${ARG_SQLITE})
    endif()
    if(ARG_REGEX_UNICODE)
        list(APPEND _pv_extra REGEX_UNICODE)
    elseif(ARG_REGEX)
        list(APPEND _pv_extra REGEX)
    endif()
    if(ARG_PDFIUM)
        list(APPEND _pv_extra PDFIUM)
    endif()
    if(ARG_EXTERNAL_SUBDIRS)
        list(APPEND _pv_extra EXTERNAL_SUBDIRS ${ARG_EXTERNAL_SUBDIRS})
    endif()
    if(ARG_LIBS)
        list(APPEND _pv_extra LIBS ${ARG_LIBS})
    endif()
    if(ARG_DEFINES)
        list(APPEND _pv_extra DEFINES ${ARG_DEFINES})
    endif()

    dil_add_preview(${ARG_DIL} NAMESPACE ${ARG_NAMESPACE} ${_pv_extra})

    if(DIL_DEBUG)
        set(_dil_android_opt_link -O0 -Wl,--build-id=sha1)  # LLDB pairs the stripped .so with its symbols by build id
    else()
        # A build id in release too: Play (and ndk-stack, Crashlytics) pair a crash's
        # stack with the uploaded symbols by it. sha1 of the output, so the same
        # sources still link to the same bytes; it costs a 36-byte note.
        set(_dil_android_opt_link -Oz -flto=full -Wl,--icf=all -Wl,--build-id=sha1)
        # libc++abi's 60 KB demangler, which only its default terminate handler
        # calls: a stub keeps it out of the archive pull (see the file), unless
        # the app says DEMANGLER (dil_app_extras.cmake).
        if(NOT DIL_APP_DEMANGLER)
            target_sources(${_target} PRIVATE "${DIL_ROOT}/app/dil_no_demangler.cpp")
        endif()
        # Relocations in Android's packed form (APS2), which the loader reads
        # from API 23 on. Most of them are relative ones for vtables and
        # pointer tables; packed, an app's .rela.dyn went from 261 KB to
        # 46 KB, the installed .so 215 KB smaller and .text the same.
        set(_dil_api "${ANDROID_PLATFORM_LEVEL}")
        if(NOT _dil_api)
            set(_dil_api "${CMAKE_SYSTEM_VERSION}")
        endif()
        if(_dil_api GREATER_EQUAL 23)
            list(APPEND _dil_android_opt_link -Wl,--pack-dyn-relocs=android)
        endif()
    endif()
    target_link_options(${_target} PRIVATE
        ${_dil_android_opt_link}
        -Wl,--version-script=${_exports_map}
        -Wl,--gc-sections
        -Wl,--hash-style=gnu
        -Wl,--exclude-libs,ALL
        -Wl,-z,max-page-size=16384   # 16 KB page-size devices
        -u ANativeActivity_onCreate) # nothing references it; keep it as a GC root

    # PRIVATE, not the plain signature: dil_add_ui() links dil_support with a
    # keyword, and CMake refuses to mix keyword and plain forms on one target.
    target_link_libraries(${_target} PRIVATE
        android    # NativeActivity / ANativeWindow / AConfiguration
        EGL
        GLESv3
        log
        m)
endfunction()

# ---------------------------------------------------------------------------
# dil_app(): the one entry an app's CMakeLists calls.
# The toolchain decides what it builds; see the description above
# _dil_app_android().
# ---------------------------------------------------------------------------
include("${DIL_ROOT}/cmake/dil_notify_work.cmake")
include("${DIL_ROOT}/cmake/dil_text.cmake")
include("${DIL_ROOT}/cmake/dil_audio.cmake")
include("${DIL_ROOT}/cmake/dil_inbound.cmake")
include("${DIL_ROOT}/cmake/dil_dynamic.cmake")
include("${DIL_ROOT}/cmake/dil_variants.cmake")
include("${DIL_ROOT}/cmake/dil_manifest.cmake")
include("${DIL_ROOT}/cmake/dil_a11y.cmake")
include("${DIL_ROOT}/cmake/dil_lint.cmake")
include("${DIL_ROOT}/cmake/dil_bt_toast.cmake")
include("${DIL_ROOT}/cmake/dil_image_formats.cmake")
include("${DIL_ROOT}/cmake/dil_process.cmake")
include("${DIL_ROOT}/cmake/dil_media.cmake")
include("${DIL_ROOT}/cmake/dil_tray.cmake")
include("${DIL_ROOT}/cmake/dil_desktop_system.cmake")
include("${DIL_ROOT}/cmake/dil_ocr.cmake")
include("${DIL_ROOT}/cmake/dil_keepalive.cmake")
include("${DIL_ROOT}/cmake/dil_files.cmake")
include("${DIL_ROOT}/cmake/dil_video.cmake")
include("${DIL_ROOT}/cmake/dil_app_extras.cmake")
include("${DIL_ROOT}/cmake/dil_windows_optin.cmake")
include("${DIL_ROOT}/cmake/dil_shared_support.cmake")
include("${DIL_ROOT}/cmake/dil_windows.cmake" OPTIONAL)
include("${DIL_ROOT}/cmake/dil_linux.cmake" OPTIONAL)
include("${DIL_ROOT}/cmake/dil_macos.cmake" OPTIONAL)
include("${DIL_ROOT}/cmake/dil_ios.cmake" OPTIONAL)

function(dil_app)
    # LOCALES / TEXT / HYPHENATION are the opt-in text features (dil_text.cmake):
    # taken out here, handed to _dil_define_support() as variables.
    dil_text_split_args(_app_args ${ARGN})
    # AUDIO and its words (dil_audio.cmake), the same way.
    dil_audio_split_args(_app_args ${_app_args})
    # LINKS and SHARE_IN (dil_inbound.cmake).
    dil_inbound_split_args(_app_args ${_app_args})
    # DYNAMIC and its component names (dil_dynamic.cmake).
    dil_dynamic_split_args(_app_args ${_app_args})
    # ACCESSIBILITY (dil_a11y.cmake): off unless asked for.
    dil_a11y_split_args(_app_args ${_app_args})
    # LINT (dil_lint.cmake): the linter during the build, off unless asked for.
    dil_lint_split_args(_app_args ${_app_args})
    # BLUETOOTH and SYSTEM_TOAST (dil_bt_toast.cmake): their Android Java.
    dil_bt_toast_split_args(_app_args ${_app_args})
    # IMAGE_WEBP, IMAGE_AVIF and IMAGE_HEIC (dil_image_formats.cmake).
    dil_image_formats_split_args(_app_args ${_app_args})
    # PROCESS (dil_process.cmake): dil::process, desktop only.
    dil_process_split_args(_app_args ${_app_args})
    # MEDIA_LIBRARY (dil_media.cmake): dil::media, MediaStore on Android.
    dil_media_split_args(_app_args ${_app_args})
    # SYSTEM_TRAY (dil_tray.cmake): dil::tray and SystemTrayIcon, desktop.
    dil_tray_split_args(_app_args ${_app_args})
    # AUTOSTART, SYSTEM_VOLUME, SYSTEM_STATS, NOW_PLAYING (dil_desktop_system.cmake), desktop.
    dil_desktop_system_split_args(_app_args ${_app_args})
    # OCR (dil_ocr.cmake): dil::ocr over Tesseract, Windows first.
    dil_ocr_split_args(_app_args ${_app_args})
    # KEEP_ALIVE (dil_keepalive.cmake): dil::keepalive, Android's foreground service.
    dil_keepalive_split_args(_app_args ${_app_args})
    # FILE_TOOLS (dil_files.cmake): dil::files, Windows and Linux.
    dil_files_split_args(_app_args ${_app_args})
    # VIDEO (dil_video.cmake): dil::video and the Video element, over FFmpeg.
    dil_video_split_args(_app_args ${_app_args})
    # OPENGL_FALLBACK, CAMERA and SHARE (dil_windows_optin.cmake): parts of the Windows host.
    dil_windows_optin_split_args(_app_args ${_app_args})
    # TRANSLATIONS (the .po catalogs, into SOURCES), TARGET_SDK and DEMANGLER (dil_app_extras.cmake).
    dil_app_extras_split_args(_app_args ${_app_args})
    # A variant the project's DIL_APP_VARIANTS does not list (dil_variants.cmake).
    dil_variant_check()
    # A platform Manifest.json's "platforms" does not list (dil_manifest.cmake).
    if(ANDROID)
        dil_manifest_check_platform(android)
    elseif(WIN32)
        dil_manifest_check_platform(windows)
    elseif(DIL_PLATFORM MATCHES "^(linux|macos|ios)$")
        dil_manifest_check_platform(${DIL_PLATFORM})
    endif()
    # What dil_ship() lists is written after this call: start it empty.
    file(WRITE "${CMAKE_BINARY_DIR}/gen/dil_ship.txt" "")
    if(ANDROID)
        _dil_app_android(${_app_args})
    elseif(WIN32)
        _dil_app_windows(${_app_args})
    elseif(DIL_PLATFORM STREQUAL "linux")
        _dil_app_linux(${_app_args})
    elseif(APPLE AND DIL_PLATFORM STREQUAL "macos")
        _dil_app_macos(${_app_args})
    elseif(APPLE AND DIL_PLATFORM STREQUAL "ios")
        _dil_app_ios(${_app_args})
    else()
        message(FATAL_ERROR
            "dil_app(): DIL builds apps for Android (the NDK toolchain), Windows "
            "(build.ps1 -Platform windows), Linux (build.sh --platform linux), macOS (build.sh --platform macos) "
            "and iOS (build.sh --platform ios); "
            "this toolchain is none of them.")
    endif()
endfunction()

# The name apps used before there was a second platform.
function(dil_android_app)
    dil_app(${ARGN})
endfunction()
