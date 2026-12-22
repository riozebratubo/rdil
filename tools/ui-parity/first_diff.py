#!/usr/bin/env python3
"""The first check line where the two runners part, over the first N scripts of the last
sweep run in order (pictures, fonts and texture numbers last across scripts, so a script is
only itself after the ones before it).

    python first_diff.py [N=10] [context=6] [verts]

`verts` adds every vertex and command of each render (as bits).

Runs both runners with UI_DETAIL=1 and compares the ops and the hash / counter lines; the
frame lines are left out, as the two print floats differently.
"""
import os
import re
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
n = int(sys.argv[1]) if len(sys.argv) > 1 else 10
ctx = int(sys.argv[2]) if len(sys.argv) > 2 else 6
names = open(os.path.join(here, "out", "scripts", "list.txt")).read().split("\n")[:n]
feed = ("\n".join(names) + "\n").encode()
env = dict(os.environ, UI_DETAIL="1")
verts = len(sys.argv) > 3 and sys.argv[3] == "verts"
if verts:
    env["UI_VERTS"] = "1"
keep = re.compile(r"(> |render:|check: (dump|cache|image|animation|link|text|fired|keys|flick|\d)" + (r"|v [0-9a-f]{8} |cmd " if verts else "") + ")")


def run(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    lines = []
    for l in out.replace("\r", "").split("\n"):
        if not keep.match(l):
            continue
        # a picture's sizes are printed as floats: the status is what is compared here
        if l.startswith("check: image"):
            l = " ".join(l.split()[:5])
        if l.startswith("v "):
            l = l.split("  (")[0]
        lines.append(l)
    return lines


a = run(os.path.join(here, "out", "cpp", "Release", "ui_run.exe"))
b = run(os.path.join(here, "..", "..", "target", "release", "examples", "ui_run.exe"))
for i in range(max(len(a), len(b))):
    x = a[i] if i < len(a) else "<nothing>"
    y = b[i] if i < len(b) else "<nothing>"
    if x != y:
        for l in a[max(0, i - ctx):i]:
            print("  " + l)
        print("dil : " + x)
        for l in a[i + 1:i + 1 + ctx]:
            print("      " + l)
        print("rdil: " + y)
        for l in b[i + 1:i + 1 + ctx]:
            print("      " + l)
        sys.exit(1)
print("the same: %d lines over %d scripts" % (len(a), len(names)))
