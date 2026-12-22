# DIL's draw list behind draw_run.cpp, for rdil-render's draw-list parity check (run.ps1).
cmake_minimum_required(VERSION 3.20)
project(draw_parity CXX)
set(CMAKE_CXX_STANDARD 17)
set(DIL_ROOT ${CMAKE_CURRENT_SOURCE_DIR}/../../..)
add_executable(draw_run draw_run.cpp ${DIL_ROOT}/dil/render/dil_draw.cpp ${DIL_ROOT}/dil/render/dil_path.cpp
    ${DIL_ROOT}/dil/render/dil_path_dash.cpp ${DIL_ROOT}/dil/render/dil_path_split.cpp
    ${DIL_ROOT}/dil/render/dil_path_stencil.cpp ${DIL_ROOT}/dil/render/dil_path_hit.cpp
    ${DIL_ROOT}/dil/render/dil_gradient.cpp ${DIL_ROOT}/dil/render/dil_box_shadow.cpp
    ${DIL_ROOT}/dil/render/dil_font.cpp ${DIL_ROOT}/dil/render/dil_path_text.cpp
    ${DIL_ROOT}/dil/render/dil_font_dwrite.cpp)
target_include_directories(draw_run PRIVATE ${DIL_ROOT})

# The GL mode (run.ps1 -Gl): DIL's dil_gl.cpp instead of the null GPU, on a hidden WGL
# context; each script's frame is drawn and its pixels hashed.
get_target_property(_plain_src draw_run SOURCES)
add_executable(draw_run_gl ${_plain_src} ${DIL_ROOT}/dil/render/dil_gl.cpp ${DIL_ROOT}/dil/render/dil_layer_fx.cpp)
target_include_directories(draw_run_gl PRIVATE ${DIL_ROOT})
target_compile_definitions(draw_run_gl PRIVATE DRAW_RUN_GL=1)
target_link_libraries(draw_run_gl PRIVATE opengl32 gdi32 user32)

# The Direct3D mode (run.ps1 -D3d): DIL's dil_d3d11.cpp behind dil_gpu.cpp's dispatch, with
# Direct3D the only backend (DIL_NO_GL). Its shader headers come from rdil's checked-in
# bytecode (d3d_setup.py writes them into out/d3d-gen before this is configured).
add_executable(draw_run_d3d ${_plain_src} ${DIL_ROOT}/dil/render/dil_d3d11.cpp ${DIL_ROOT}/dil/render/dil_gpu.cpp
    ${DIL_ROOT}/dil/render/dil_layer_fx.cpp)
target_include_directories(draw_run_d3d PRIVATE ${DIL_ROOT} ${CMAKE_CURRENT_SOURCE_DIR}/out/d3d-gen)
target_compile_definitions(draw_run_d3d PRIVATE DRAW_RUN_GL=1 DRAW_RUN_D3D=1 DIL_HAVE_D3D11=1 DIL_GPU_DISPATCH=1 DIL_NO_GL=1)
target_link_libraries(draw_run_d3d PRIVATE d3d11 dxgi dcomp gdi32 user32)

# The Vulkan mode (run.ps1 -Vulkan): DIL's dil_vulkan.cpp, headless, behind dil_gpu.cpp's
# dispatch. vk_setup.py writes what it needs of Linux and of the SDK into out/.
add_executable(draw_run_vk ${_plain_src} ${CMAKE_CURRENT_SOURCE_DIR}/out/vk-gen/as_linux_dil_vulkan.cpp
    ${CMAKE_CURRENT_SOURCE_DIR}/out/vk-gen/as_linux_dil_gpu.cpp ${DIL_ROOT}/dil/render/dil_layer_fx.cpp)
target_include_directories(draw_run_vk PRIVATE ${DIL_ROOT} ${CMAKE_CURRENT_SOURCE_DIR}/out/vk-headers
    ${CMAKE_CURRENT_SOURCE_DIR}/out/vk-shim ${CMAKE_CURRENT_SOURCE_DIR}/out/vk-gen)
target_compile_definitions(draw_run_vk PRIVATE DRAW_RUN_GL=1 DRAW_RUN_VK=1 DIL_HAVE_VULKAN=1 DIL_GPU_DISPATCH=1 NOMINMAX)
target_link_libraries(draw_run_vk PRIVATE gdi32 user32)
# (DIL declares its Vulkan window types for Linux only: vk_setup.py's as_linux_*.cpp include
# dil_vulkan.cpp and dil_gpu.cpp with __linux__ defined)

# The same with DIL_TEXT_HYPHEN (dil_app's HYPHENATION) and every language's patterns:
# run.ps1 -Fonts -Hyphen.
get_target_property(_src draw_run SOURCES)
file(GLOB _hy ${DIL_ROOT}/dil/render/hyph/dil_hy_*.cpp)
add_executable(draw_run_hy ${_src} ${DIL_ROOT}/dil/render/dil_hyphen.cpp ${_hy})
target_include_directories(draw_run_hy PRIVATE ${DIL_ROOT})
target_compile_definitions(draw_run_hy PRIVATE DIL_TEXT_HYPHEN=1)

# ...and with TEXT bidi (DIL_TEXT_BIDI: dil_textcx.cpp over dil_bidi.cpp, a glyph per
# character): run.ps1 -Fonts -Bidi.
add_executable(draw_run_bidi ${_src} ${DIL_ROOT}/dil/render/dil_textcx.cpp ${DIL_ROOT}/dil/render/dil_bidi.cpp)
target_include_directories(draw_run_bidi PRIVATE ${DIL_ROOT})
target_compile_definitions(draw_run_bidi PRIVATE DIL_TEXT_BIDI=1)

# ...and with TEXT shaping (DIL_TEXT_SHAPING: HarfBuzz): run.ps1 -Fonts -Shaping.
add_executable(draw_run_shape ${_src} ${DIL_ROOT}/dil/render/dil_textcx.cpp ${DIL_ROOT}/dil/render/dil_bidi.cpp
    ${DIL_ROOT}/dil/third_party/harfbuzz/dil_harfbuzz.cc)
target_include_directories(draw_run_shape PRIVATE ${DIL_ROOT} ${DIL_ROOT}/dil/third_party/harfbuzz)
target_compile_definitions(draw_run_shape PRIVATE DIL_TEXT_BIDI=1 DIL_TEXT_SHAPING=1)
if(MSVC)
    target_compile_options(draw_run_shape PRIVATE /bigobj)
endif()

# ...and with TEXT emoji (DIL_TEXT_EMOJI: dil_textcolor.cpp, PNG glyphs by dil_png.cpp):
# run.ps1 -Fonts -Emoji.
get_target_property(_shape_src draw_run_shape SOURCES)
add_executable(draw_run_emoji ${_shape_src} ${DIL_ROOT}/dil/render/dil_textcolor.cpp
    ${DIL_ROOT}/dil/runtime/dil_png.cpp ${DIL_ROOT}/dil/runtime/dil_inflate.cpp)
target_include_directories(draw_run_emoji PRIVATE ${DIL_ROOT} ${DIL_ROOT}/dil/third_party/harfbuzz)
target_compile_definitions(draw_run_emoji PRIVATE DIL_TEXT_BIDI=1 DIL_TEXT_SHAPING=1 DIL_TEXT_EMOJI=1)
if(MSVC)
    target_compile_options(draw_run_emoji PRIVATE /bigobj)
endif()
