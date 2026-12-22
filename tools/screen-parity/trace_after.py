#!/usr/bin/env python3
"""trace.py for a difference that needs an earlier script in the same process (carry.py
finds which): runs both, and shows where the two runners first part in what the second
printed.

    python trace_after.py <screen> <earlier sNNNN> <sNNNN> [context=8]
"""
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
screen, first, name = sys.argv[1], sys.argv[2], sys.argv[3]
context = int(sys.argv[4]) if len(sys.argv) > 4 else 8
feed = "".join("%s %s\n" % (screen, os.path.join(here, "out", "scripts", screen, n + ".txt")) for n in (first, name)).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def run(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    return out.replace("\r", "").split("\n")


a = run(os.path.join(here, "out", "cpp", "Release", "screen_run.exe"))
b = run(os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe"))
for i in range(max(len(a), len(b))):
    x = a[i] if i < len(a) else "<end>"
    y = b[i] if i < len(b) else "<end>"
    if x != y:
        print("line", i)
        print("\n".join("  " + l for l in a[max(0, i - context):i]))
        print("dil : " + "\n      ".join(a[i:i + context]))
        print("rdil: " + "\n      ".join(b[i:i + context]))
        break
else:
    print("the same: %d lines" % len(a))
