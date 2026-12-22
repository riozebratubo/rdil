#!/usr/bin/env python3
"""Items of one height in both runners' detail of a script, decoded, where they differ.

    python bars.py <screen> <sNNNN> <height-px> [<height-px> ...]

Give a screen one small Rectangle per value of interest, each with a height of its own and
the value as its width: this then names the value that parts, and at which dump.
"""
import os
import struct
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
screen, name = sys.argv[1], sys.argv[2]
heights = [float(h) for h in sys.argv[3:]]
script = os.path.join(here, "out", "scripts", screen, name + ".txt")
env = dict(os.environ, SCREEN_DETAIL="1")


def f(h):
    return struct.unpack(">f", bytes.fromhex(h))[0]


def run(exe):
    out = subprocess.run([exe], input=("%s %s\n" % (screen, script)).encode(), capture_output=True, env=env).stderr.decode("utf-8", "replace")
    seen = []
    for line in out.split("\n"):
        w = line.split()
        if len(w) == 5 and w[0] == "item" and any(abs(f(w[4]) - h) < 0.01 for h in heights):
            seen.append((round(f(w[4]), 3), round(f(w[3]), 3)))
    return seen


a = run(os.path.join(here, "out", "cpp", "Release", "screen_run.exe"))
b = run(os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe"))
print("dil %d, rdil %d" % (len(a), len(b)))
for i, (x, y) in enumerate(zip(a, b)):
    if x != y:
        print("first at sample %d: (height, width) dil %s rdil %s" % (i, x, y))
        print("  before:", a[max(0, i - 8):i])
        sys.exit(1)
print("the same")
