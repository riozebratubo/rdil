# rdil on a Raspberry Pi Pico 2: an app's Rust static library and this board's C, linked by
# the Pico SDK into firmware.
#
#   cmake -S crates/rdil-host-embedded/pico -B build/<app>-pico -G Ninja
#         -DRDIL_APP=<name> -DRDIL_APP_LIB=<path to lib<name>_fw.a>
#         -DPICO_BOARD=pico2 -DPICO_PLATFORM=rp2350-arm-s -DPICO_TOOLCHAIN_PATH=<arm-none-eabi GCC>
#
# with PICO_SDK_PATH in the environment. tools/embedded/thermostat-pico.ps1 does all of it,
# the Rust build first. README.md says how the Rust half is built and why that way.
cmake_minimum_required(VERSION 3.22)

if(NOT RDIL_APP OR NOT RDIL_APP_LIB)
    message(FATAL_ERROR "say -DRDIL_APP=<name> and -DRDIL_APP_LIB=<the app's static library>")
endif()

include($ENV{PICO_SDK_PATH}/external/pico_sdk_import.cmake)
project(${RDIL_APP} LANGUAGES C CXX ASM)
pico_sdk_init()

add_executable(${RDIL_APP} rdil_board_pico.c)
target_compile_options(${RDIL_APP} PRIVATE -Wall -Wextra)
if(RDIL_BOARD_DEFINES)
    target_compile_definitions(${RDIL_APP} PRIVATE ${RDIL_BOARD_DEFINES})
endif()
# What a panic says, and rdil's log: on the UART.
pico_enable_stdio_uart(${RDIL_APP} 1)
pico_enable_stdio_usb(${RDIL_APP} 0)
target_link_libraries(${RDIL_APP} PRIVATE pico_stdlib hardware_spi "${RDIL_APP_LIB}")
target_link_options(${RDIL_APP} PRIVATE -Wl,--gc-sections)
set_target_properties(${RDIL_APP} PROPERTIES SUFFIX ".elf")
