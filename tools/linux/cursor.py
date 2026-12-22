#!/usr/bin/env python3
"""The name of the pointer's cursor now, on the X server of headless.sh --x11 (XFixes)."""
import ctypes as c
import os
import sys

if "RDIL_HEADLESS_TMP" not in os.environ:
    sys.exit("cursor.py: only inside headless.sh --x11")


class Image(c.Structure):
    _fields_ = [("x", c.c_short), ("y", c.c_short), ("width", c.c_ushort), ("height", c.c_ushort),
                ("xhot", c.c_ushort), ("yhot", c.c_ushort), ("serial", c.c_ulong),
                ("pixels", c.POINTER(c.c_ulong)), ("atom", c.c_ulong), ("name", c.c_char_p)]


x = c.CDLL("libX11.so.6")
fixes = c.CDLL("libXfixes.so.3")
x.XOpenDisplay.restype = c.c_void_p
fixes.XFixesGetCursorImage.restype = c.POINTER(Image)
fixes.XFixesGetCursorImage.argtypes = [c.c_void_p]
display = x.XOpenDisplay(None)
if not display:
    sys.exit("cursor.py: no display")
image = fixes.XFixesGetCursorImage(display)
i = image.contents
print((i.name or b"").decode() or "unnamed", i.width, i.height, i.xhot, i.yhot)
