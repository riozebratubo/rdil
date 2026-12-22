#!/usr/bin/env python3
"""trace.py, passing over the paint caches' bookkeeping lines: where what is DRAWN first
parts.

    python trace_draw.py <screen> <sNNNN> [context=8]
"""
import difflib
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
screen, name = sys.argv[1], sys.argv[2]
ctx = int(sys.argv[3]) if len(sys.argv) > 3 else 8
script = os.path.join(here, "out", "scripts", screen, name + ".txt")
feed = ("%s %s\n" % (screen, script)).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def run(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    return [l for l in out.replace("\r", "").split("\n") if l and "caches:" not in l and l.strip() != "cache"]


a = run(os.path.join(here, "out", "cpp", "Release", "screen_run.exe"))
b = run(os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe"))
for i in range(max(len(a), len(b))):
    x = a[i] if i < len(a) else "<nothing>"
    y = b[i] if i < len(b) else "<nothing>"
    if x != y:
        for l in a[max(0, i - ctx):i]:
            print("  " + l)
        for k in range(ctx):
            p = a[i + k] if i + k < len(a) else ""
            q = b[i + k] if i + k < len(b) else ""
            print("%s %-70s | %s" % (" " if p == q else "!", p[:70], q[:70]))
        break
else:
    print("nothing drawn differs")
