# DIL's runtime behind dilc's generated screens, for rdilc's screen parity check (run.ps1).
# The sources are the ones DIL's own generated-screen tests link
# (tests/runtime-platform/paint-cache-dtest.ps1), with the desktop support file.
cmake_minimum_required(VERSION 3.20)
project(screen_parity CXX)
set(CMAKE_CXX_STANDARD 17)
# DIL's checkout: -DDIL_ROOT (run.ps1 and controls.ps1 pass theirs), DIL_ROOT in the environment, else the
# one beside rdil. RDIL_ROOT is this repository: the screens' own native headers are named from it.
if(NOT DEFINED DIL_ROOT)
    if(DEFINED ENV{DIL_ROOT})
        file(TO_CMAKE_PATH "$ENV{DIL_ROOT}" DIL_ROOT)
    else()
        get_filename_component(DIL_ROOT ${CMAKE_CURRENT_SOURCE_DIR}/../../../dil ABSOLUTE)
    endif()
endif()
get_filename_component(RDIL_ROOT ${CMAKE_CURRENT_SOURCE_DIR}/../.. ABSOLUTE)
if(NOT DEFINED OUT)
    set(OUT ${CMAKE_CURRENT_SOURCE_DIR}/out)
endif()
set(_runtime dil dil_input dil_tap dil_drag dil_pinch dil_wheel dil_mousearea dil_focus dil_item dil_row dil_flow dil_grid
    dil_stack dil_anim dil_easing dil_animation dil_anim_group dil_anim_property dil_anim_action dil_anim_spring
    dil_anim_smoothed dil_behavior dil_anim_anchor dil_anim_parent dil_view_transition dil_textbuffer dil_validator
    dil_textinput dil_input_mask dil_file_dialog dil_pick dil_drop dil_flick dil_fling dil_scrollbar dil_builtins dil_log
    dil_unicode dil_regex dil_i18n dil_date dil_a11y dil_screen dil_settings dil_window dil_fontelems dil_timer dil_after
    dil_model dil_loader dil_created dil_signal dil_view dil_shape dil_shape_ext dil_shader_effect dil_effects
    dil_perspective dil_pathview dil_table dil_tree dil_reflect dil_image dil_png dil_jpeg dil_gif dil_inflate dil_rich
    dil_rich_parse dil_markdown dil_rich_md dil_canvas dil_gradient_item dil_rect_shadow dil_painted dil_png_write dil_deflate dil_jpeg_write dil_vicon dil_date_parse dil_date_relative dil_date_zone dil_builtins_collate dil_locale_case dil_normalize dil_collate dil_collate_root dil_clipboard_mime
    dil_touch dil_dyntr dil_glow dil_material)
# the controls mode (run.ps1 -Style): what dil/controls' native bodies call
if(DEFINED STYLE)
    list(APPEND _runtime dil_checkgroup dil_popup dil_tip dil_swipe dil_nav)
    if(STYLE STREQUAL "material2")
        # (dil_material is in the list above)
    endif()
endif()
list(TRANSFORM _runtime PREPEND ${DIL_ROOT}/dil/runtime/)
list(TRANSFORM _runtime APPEND .cpp)
# Material You's Theme.m3 (dynamic colour, D63): the scheme maker
if(DEFINED STYLE AND STYLE STREQUAL "materialyou")
    set(_mcu ${DIL_ROOT}/dil/third_party/mcu)
    list(APPEND _runtime ${DIL_ROOT}/dil/color/dil_dynamic_color.cpp ${_mcu}/cam/cam.cc ${_mcu}/cam/hct_solver.cc
        ${_mcu}/cam/hct.cc ${_mcu}/cam/viewing_conditions.cc ${_mcu}/contrast/contrast.cc ${_mcu}/dislike/dislike.cc
        ${_mcu}/quantize/lab.cc ${_mcu}/temperature/temperature_cache.cc ${_mcu}/utils/utils.cc)
endif()
file(GLOB _render ${DIL_ROOT}/dil/render/*.cpp)
# no GPU backend: the runner has a null one, numbered as rdil-render's is, so glyphs are drawn
list(FILTER _render EXCLUDE REGEX "dil_(gl|gpu|d3d11|vulkan)\\.cpp$")
# the generated screens: gen.py lists them
file(STRINGS ${OUT}/cpp_sources.txt _screens)
# MultiPointTouchArea and the Host (dyn) for the docs' examples (tools/docs/doc_parity.ps1, D88)
set(_dyn ${DIL_ROOT}/dil/dyn/dil_dyn.cpp ${DIL_ROOT}/dil/dyn/dil_dyn_doc.cpp)
add_executable(screen_run ${OUT}/cpp_main.cpp ${_screens} ${_runtime} ${_render} ${_dyn} ${DIL_ROOT}/dil/support/dil_desktop.cpp ${DIL_ROOT}/dil/json/dil_json.cpp
    # Notification.*: the front with no backend (it logs and toasts what is shown)
    ${DIL_ROOT}/dil/notify/dil_notify.cpp ${DIL_ROOT}/dil/notify/dil_notify_none.cpp ${DIL_ROOT}/dil/notify/dil_system_toast_none.cpp ${DIL_ROOT}/dil/runtime/dil_toast.cpp)
target_include_directories(screen_run PRIVATE ${DIL_ROOT} ${RDIL_ROOT} ${OUT}/gen)
# NOT the machine's clipboard: dil_desktop.cpp's clipboard_text / set_clipboard_text are the
# OS's, and an editor's copy, cut and paste call them. A scripted Ctrl+C wrote over the
# user's clipboard, and what the user had copied decided whether DIL's touch bar showed
# Paste (found 2026-12-08). Renamed away here; runner_head.cpp has the runner's own, in
# memory, emptied before every script.
set_source_files_properties(${DIL_ROOT}/dil/support/dil_desktop.cpp PROPERTIES COMPILE_DEFINITIONS
    "clipboard_text=dil_os_clipboard_text_unused;set_clipboard_text=dil_os_set_clipboard_text_unused")
# (as DIL's generated-screen tests are built: the reflection file is part of the list)
target_compile_definitions(screen_run PRIVATE _CRT_SECURE_NO_WARNINGS NOMINMAX DIL_TEST_HOOKS)
if(DEFINED STYLE)
    string(TOUPPER ${STYLE} _style_up)
    target_compile_definitions(screen_run PRIVATE DIL_STYLE_${_style_up} SCREEN_CONTROLS)
endif()
target_link_libraries(screen_run PRIVATE opengl32 user32)
# every screen is a local of one generated function: past ~300 screens its frame is more than
# the default 1 MB of stack (the runner died at start with 0xC00000FD)
if(MSVC)
    target_link_options(screen_run PRIVATE /STACK:268435456)
endif()
if(MSVC)
    target_compile_options(screen_run PRIVATE /MP6 /bigobj)
endif()
