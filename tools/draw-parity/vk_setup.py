#!/usr/bin/env python3
"""What run.ps1 -Vulkan's C++ runner is built from (DECISIONS.md D22), written into <out>:

  vk-headers/vulkan/*.h          Khronos' headers (vk_headers.py fetches them once)
  vk-shim/dlfcn.h                dlopen / dlsym / dlclose over vulkan-1.dll: DIL's Vulkan
                                 backend is Linux's, and this is all of Linux it needs
  vk-gen/as_linux_*.cpp          dil_vulkan.cpp and dil_gpu.cpp included with __linux__ defined
  vk-gen/dil_spirv_builtins.h    the built-in shaders, as `rdilc --spirv-builtins` writes
                                 the C++ header (the words rdil's own backend draws with:
                                 tools/builtin-shaders/gen.py --check holds them equal to
                                 DIL's dilc's)

    python vk_setup.py <out>
"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.normpath(os.path.join(HERE, "..", ".."))

SHIM = """// dlfcn.h for DIL's dil_vulkan.cpp on Windows (tools/draw-parity/vk_setup.py wrote this).
#pragma once
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#define RTLD_NOW 0
#define RTLD_LOCAL 0
static inline void* dlopen(const char*, int) { return (void*)LoadLibraryA("vulkan-1.dll"); }
static inline void* dlsym(void* h, const char* name) { return (void*)GetProcAddress((HMODULE)h, name); }
static inline int   dlclose(void* h) { return FreeLibrary((HMODULE)h) ? 0 : 1; }
"""


def main():
    out = os.path.abspath(sys.argv[1])
    subprocess.run([sys.executable, os.path.join(HERE, "vk_headers.py"), os.path.join(out, "vk-headers")], check=True, capture_output=True)
    os.makedirs(os.path.join(out, "vk-shim"), exist_ok=True)
    with open(os.path.join(out, "vk-shim", "dlfcn.h"), "w", newline="\n") as f:
        f.write(SHIM)
    gen = os.path.join(out, "vk-gen")
    os.makedirs(gen, exist_ok=True)
    r = subprocess.run(["cargo", "run", "-q", "--release", "-p", "rdilc", "--", "--spirv-builtins", os.path.join(gen, "dil_spirv_builtins.h")], cwd=RUST, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit("rdilc --spirv-builtins failed:\n" + r.stdout + r.stderr)
    # DIL declares its Vulkan window types for Linux only: its two files, compiled as if there
    for name in ["dil_vulkan", "dil_gpu"]:
        with open(os.path.join(gen, "as_linux_%s.cpp" % name), "w", newline="\n") as f:
            f.write("// %s.cpp as a Linux build has it (tools/draw-parity/vk_setup.py wrote this).\n#define __linux__ 1\n#include \"dil/render/%s.cpp\"\n" % (name, name))
    print("vulkan headers, the dlfcn shim and dil_spirv_builtins.h are in " + out)


if __name__ == "__main__":
    main()
