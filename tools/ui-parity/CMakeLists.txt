# DIL's runtime behind ui_run.cpp, for rdil-ui's layout parity check (run.ps1). The sources
# are the ones DIL's own layout test links (tests/runtime-layout/layout-dtest.ps1): the
# runtime files layout reaches, and all of the renderer, which dil.cpp needs for a frame.
cmake_minimum_required(VERSION 3.20)
project(ui_parity CXX)
set(CMAKE_CXX_STANDARD 17)
set(DIL_ROOT ${CMAKE_CURRENT_SOURCE_DIR}/../../..)
set(_runtime dil.cpp dil_log.cpp dil_i18n.cpp dil_builtins.cpp dil_unicode.cpp dil_input.cpp dil_tap.cpp dil_drag.cpp dil_pinch.cpp dil_wheel.cpp
    dil_mousearea.cpp dil_focus.cpp dil_flick.cpp dil_fling.cpp dil_scrollbar.cpp
    dil_drop.cpp dil_touch.cpp dil_easing.cpp dil_anim.cpp dil_animation.cpp dil_anim_group.cpp dil_anim_property.cpp dil_anim_action.cpp dil_anim_spring.cpp dil_anim_smoothed.cpp dil_behavior.cpp dil_item.cpp dil_row.cpp dil_flow.cpp dil_grid.cpp dil_stack.cpp dil_after.cpp
    dil_rich.cpp dil_rich_parse.cpp dil_markdown.cpp dil_rich_md.cpp
    dil_image.cpp dil_png.cpp dil_jpeg.cpp dil_gif.cpp dil_inflate.cpp)
list(TRANSFORM _runtime PREPEND ${DIL_ROOT}/dil/runtime/)
file(GLOB _render ${DIL_ROOT}/dil/render/*.cpp)
# no GPU backend: ui_run.cpp has a null one, numbered as rdil-render's is
list(FILTER _render EXCLUDE REGEX "dil_(gl|gpu|d3d11|vulkan|layer_fx)\\.cpp$")
add_executable(ui_run ui_run.cpp ${_runtime} ${_render})
target_include_directories(ui_run PRIVATE ${DIL_ROOT})
target_compile_definitions(ui_run PRIVATE _CRT_SECURE_NO_WARNINGS NOMINMAX)
target_link_libraries(ui_run PRIVATE opengl32)
if(MSVC)
    target_compile_options(ui_run PRIVATE /MP)
endif()
