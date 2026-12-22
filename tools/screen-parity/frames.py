#!/usr/bin/env python3
"""One script of the last run through both runners, frame by frame and side by side: only
the ops, the draw commands, the cache counters and the frame hash of each frame (trace.py
shows the first differing line of everything; this shows where the frames start to part,
which is what a one-frame-early or one-frame-late difference looks like).

    python frames.py <screen> <sNNNN> [lines=60]

`!` marks a line that differs; DIL is on the left, rdil on the right.
"""
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
screen, name = sys.argv[1], sys.argv[2]
most = int(sys.argv[3]) if len(sys.argv) > 3 else 60
feed = ("%s %s\n" % (screen, os.path.join(here, "out", "scripts", screen, name + ".txt"))).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def run(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    return [l for l in out.replace("\r", "").split("\n") if l.startswith((">", "caches", "frame:", "cmd"))]


a = run(os.path.join(here, "out", "cpp", "Release", "screen_run.exe"))
b = run(os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe"))
for i in range(min(max(len(a), len(b)), most)):
    x = a[i] if i < len(a) else ""
    y = b[i] if i < len(b) else ""
    print(("  " if x == y else "! ") + x[:70].ljust(72) + "| " + y[:70])
