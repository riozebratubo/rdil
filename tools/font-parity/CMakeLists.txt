# DIL's stb_truetype and stb_rect_pack behind font_dump.cpp, for rdil-render's font parity
# check (run.ps1). Built Release, as DIL's apps are.
cmake_minimum_required(VERSION 3.20)
project(font_parity CXX)
set(CMAKE_CXX_STANDARD 17)
set(DIL_ROOT ${CMAKE_CURRENT_SOURCE_DIR}/../../..)
add_executable(font_dump font_dump.cpp)
target_include_directories(font_dump PRIVATE ${DIL_ROOT})
