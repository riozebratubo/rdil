#!/usr/bin/env python3
"""Frame by frame, each runner's paint-cache counters and which items hold a cache (the
number is the item's place in tree order), for a script that differs in them.

    python caches.py <screen> <sNNNN> [frames=12]
"""
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
screen, name = sys.argv[1], sys.argv[2]
most = int(sys.argv[3]) if len(sys.argv) > 3 else 12
feed = ("%s %s\n" % (screen, os.path.join(here, "out", "scripts", screen, name + ".txt"))).encode()
for who, exe in (("dil", os.path.join(here, "out", "cpp", "Release", "screen_run.exe")),
                 ("rdil", os.path.normpath(os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe")))):
    out = subprocess.run([exe], input=feed, capture_output=True, env=dict(os.environ, SCREEN_DETAIL="1")).stderr.decode("utf-8", "replace").replace("\r", "").split("\n")
    frame, n, marks, ops, counters = 0, 0, [], [], ""
    for line in out:
        s = line.strip()
        if s.startswith("item "):
            n += 1
        elif s == "cache":
            marks.append(n)
        elif s.startswith("caches:"):
            counters = s[8:]
        elif s.startswith(">"):
            ops.append(s[2:])
        elif s.startswith("frame:"):
            frame += 1
            if frame <= most:
                print(who.ljust(4), frame, counters, "cached", marks, "after", [o for o in ops if not o.startswith("frame")][-4:])
            n, marks, ops = 0, [], []
