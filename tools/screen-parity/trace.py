#!/usr/bin/env python3
"""One script of the last screen parity run through both runners with SCREEN_DETAIL=1, and
the first line where they part.

    python trace.py [--style <s>] <screen> <sNNNN> [context=8]

`--style` asks about the controls' run in that style (controls.ps1).
"""
import os
import subprocess
import sys

from where import run_of

out_dir, cpp_exe, rs_exe, argv = run_of(sys.argv[1:])
screen, name = argv[0], argv[1]
ctx = int(argv[2]) if len(argv) > 2 else 8
if screen == "first":
    # `trace.py first <N>`: the first N scripts of the run, in order (fonts and the atlas
    # last across scripts, so a script is only itself after the ones before it)
    lines = open(os.path.join(out_dir, "list.txt")).read().split("\n")[:int(name)]
    feed = ("\n".join(lines) + "\n").encode()
else:
    script = os.path.join(out_dir, "scripts", screen, name + ".txt")
    feed = ("%s %s\n" % (screen, script)).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def run(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    # (a paint stamp is a count of its own on each side: stamps.py and cache_diff.py read them)
    return [l for l in out.replace("\r", "").split("\n") if l and not l.strip().startswith("stamp ")]


a = run(cpp_exe)
b = run(rs_exe)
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
print("the same: %d lines" % len(a))
