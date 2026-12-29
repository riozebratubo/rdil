# DIL's search engine behind search_dump.cpp, for rdil-search's parity check (run.ps1).
# DIL_ROOT is given by run.ps1: DIL's checkout.
cmake_minimum_required(VERSION 3.20)
project(search_parity CXX)
set(CMAKE_CXX_STANDARD 17)
add_executable(search_dump search_dump.cpp)
target_include_directories(search_dump PRIVATE ${DIL_ROOT})
