#!/usr/bin/env python3
"""Checks the GL constants in crates/rdil-sys/src/gl.rs against Khronos' own headers
(the Android NDK's GLES3/gl3.h and GLES2/gl2ext.h, and the Windows SDK's gl.h for what
OpenGL ES does not name): every constant rdil declares must have the header's value.

    python tools/gl-consts/check.py <dir with GLES3/gl3.h> [more header files...]
"""
import os
import re
import sys

here = os.path.dirname(os.path.abspath(__file__))
src = open(os.path.join(here, "..", "..", "crates", "rdil-sys", "src", "gl.rs"), encoding="utf-8").read()
block = src[src.index("consts! {"):]
block = block[:block.index("\n}\n")]
ours = {m.group(1): int(m.group(2), 16) if m.group(2).startswith("0x") else int(m.group(2))
        for m in re.finditer(r"(\w+) = (0x[0-9A-Fa-f]+|\d+);", block)}

theirs = {}
headers = []
for arg in sys.argv[1:]:
    if os.path.isdir(arg):
        for root, _, files in os.walk(arg):
            headers += [os.path.join(root, f) for f in files if f.endswith(".h")]
    else:
        headers.append(arg)
for h in headers:
    for m in re.finditer(r"#define\s+GL_(\w+)\s+(0x[0-9A-Fa-f]+|\d+)\b", open(h, encoding="utf-8", errors="replace").read()):
        v = int(m.group(2), 16) if m.group(2).startswith("0x") else int(m.group(2))
        theirs.setdefault(m.group(1), v)

bad = missing = 0
for name, v in sorted(ours.items()):
    # the swizzle names carry no suffix in GL 3.3 and none in ES 3
    if name not in theirs:
        missing += 1
        print("not in the headers given:", name)
    elif theirs[name] != v:
        bad += 1
        print("WRONG %s: ours 0x%04X, the header's 0x%04X" % (name, v, theirs[name]))
print("%d constants, %d wrong, %d not found" % (len(ours), bad, missing))
sys.exit(1 if bad else 0)
