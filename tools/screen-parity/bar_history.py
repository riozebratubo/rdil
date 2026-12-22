#!/usr/bin/env python3
"""The width of the first probe bar after each op of a script, in both runners, from where
they first differ (see bars.py).

    python bar_history.py <screen> <sNNNN> <height-px> [before=30]
"""
import os
import struct
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
screen, name, height = sys.argv[1], sys.argv[2], float(sys.argv[3])
before = int(sys.argv[4]) if len(sys.argv) > 4 else 30
feed = ("%s %s\n" % (screen, os.path.join(here, "out", "scripts", screen, name + ".txt"))).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def f(h):
    return struct.unpack(">f", bytes.fromhex(h))[0]


def run(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    rows, op, width = [], None, None
    for line in out.replace("\r", "").split("\n"):
        w = line.split()
        if not w:
            continue
        if w[0] == ">":
            if op is not None:
                rows.append((op, width))
            op = line[2:]
        elif len(w) == 5 and w[0] == "item" and abs(f(w[4]) - height) < 0.01 and abs(f(w[1])) < 0.01:
            width = round(f(w[3]), 2)
    rows.append((op, width))
    return rows


a = run(os.path.join(here, "out", "cpp", "Release", "screen_run.exe"))
b = run(os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe"))
at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), None)
if at is None:
    print("the same")
    sys.exit(0)
for i in range(max(0, at - before), min(len(a), at + 4)):
    print("%-34s dil %-8s rdil %s" % (a[i][0], a[i][1], b[i][1]))
