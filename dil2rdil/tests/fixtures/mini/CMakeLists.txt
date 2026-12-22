# dil2rdil's fixture: a small DIL app with one of each pattern dil2rdil translates
# (dil2rdil/tests/convert.rs). Not built by DIL; dilc and libclang read it.
cmake_minimum_required(VERSION 3.22)
project(mini CXX C)

include(${CMAKE_CURRENT_SOURCE_DIR}/../../../../from-dil/dil/CMakeLists.txt)

dil_app(
    SOURCES  main.cpp
             mini_app.cpp
    DIL      ${CMAKE_CURRENT_SOURCE_DIR}/mini.dil
    INCLUDES ${CMAKE_CURRENT_SOURCE_DIR}
    VERSION_NAME 2.1
    VERSION_CODE 7)
