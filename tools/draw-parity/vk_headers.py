#!/usr/bin/env python3
"""Khronos' Vulkan headers for the tools that need them (DECISIONS.md D22): downloaded at a
pinned tag into <out>/vulkan, not vendored. What run.ps1 -Vulkan builds DIL's dil_vulkan.cpp
against on Windows, and what tools/com-layout/vulkan_check.py compares rdil-sys's
hand-written Vulkan binding with.

    python vk_headers.py <out>      # fetches once; a second run finds them there
"""
import os
import sys
import urllib.request

TAG = "v1.2.198"   # before vulkan_core.h began to include the video codec headers
FILES = ["vulkan_core.h", "vk_platform.h"]
BASE = "https://raw.githubusercontent.com/KhronosGroup/Vulkan-Headers/%s/include/vulkan/" % TAG


def main():
    out = os.path.join(sys.argv[1], "vulkan")
    os.makedirs(out, exist_ok=True)
    for name in FILES:
        path = os.path.join(out, name)
        if os.path.exists(path) and os.path.getsize(path) > 1000:
            continue
        req = urllib.request.Request(BASE + name, headers={"User-Agent": "vk-headers-fetch"})
        data = urllib.request.urlopen(req, timeout=60).read()
        with open(path, "wb") as f:
            f.write(data)
        print("fetched %s (%d bytes)" % (name, len(data)))
    print(os.path.dirname(out))


if __name__ == "__main__":
    main()
