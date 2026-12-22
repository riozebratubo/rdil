# DIL's decoders behind dump.cpp, for rdil-image's parity check (README.md).
cmake_minimum_required(VERSION 3.20)
project(image_parity CXX C)
set(CMAKE_CXX_STANDARD 17)
set(DIL_ROOT ${CMAKE_CURRENT_SOURCE_DIR}/../../..)
add_executable(image_dump
    dump.cpp
    ${DIL_ROOT}/dil/runtime/dil_inflate.cpp
    ${DIL_ROOT}/dil/runtime/dil_deflate.cpp
    ${DIL_ROOT}/dil/runtime/dil_png_write.cpp
    ${DIL_ROOT}/dil/runtime/dil_jpeg_write.cpp
    ${DIL_ROOT}/dil/runtime/dil_png.cpp
    ${DIL_ROOT}/dil/runtime/dil_jpeg.cpp
    ${DIL_ROOT}/dil/runtime/dil_gif.cpp
    ${DIL_ROOT}/dil/runtime/dil_webp.cpp
    ${DIL_ROOT}/dil/runtime/dil_heif.cpp
    ${DIL_ROOT}/dil/runtime/dil_avif.cpp
    ${DIL_ROOT}/dil/runtime/dil_heic_win32.cpp)
target_include_directories(image_dump PRIVATE ${DIL_ROOT})
# dav1d, as an app with IMAGE_AVIF builds it
include(${DIL_ROOT}/dil/cmake/dil_image_formats.cmake)
dil_dav1d_library(${DIL_ROOT}/dil _dav1d)
target_link_libraries(image_dump PRIVATE ${_dav1d} windowscodecs ole32)
add_executable(svg_dump svg_dump.cpp ${DIL_ROOT}/dil/compiler/dil_svg.cpp)
target_include_directories(svg_dump PRIVATE ${DIL_ROOT}/dil/compiler)
add_executable(rich_dump rich_dump.cpp ${DIL_ROOT}/dil/runtime/dil_rich_parse.cpp ${DIL_ROOT}/dil/runtime/dil_rich_md.cpp)
target_include_directories(rich_dump PRIVATE ${DIL_ROOT})
add_executable(glsl_dump glsl_dump.cpp ${DIL_ROOT}/dil/compiler/dil_glsl_subset.cpp ${DIL_ROOT}/dil/compiler/dil_stack.cpp
    ${DIL_ROOT}/dil/compiler/dil_hlsl.cpp ${DIL_ROOT}/dil/compiler/dil_msl.cpp
    ${DIL_ROOT}/dil/compiler/dil_spirv.cpp)
target_include_directories(glsl_dump PRIVATE ${DIL_ROOT}/dil/compiler)
