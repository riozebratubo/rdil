#!/usr/bin/env python3
"""After run.ps1: how many scripts of the last run differ, screen by screen, and the first
few differing scripts of each (run.ps1 itself names only the first 20 of the run).

    python by_screen.py [--style <s>] [screens...]       (none: all)

`--style` asks about the controls' run in that style (controls.ps1).
"""
import os
import subprocess
import sys

from where import run_of

out_dir, cpp_exe, rs_exe, argv = run_of(sys.argv[1:])
lines = [l for l in open(os.path.join(out_dir, "list.txt")).read().split("\n") if l]
want = set(argv)
if want:
    lines = [l for l in lines if l.split(" ")[0] in want]
feed = ("\n".join(lines) + "\n").encode()


def run(exe):
    return subprocess.run([exe], input=feed, capture_output=True).stdout.decode("utf-8", "replace").replace("\r", "").split("\n")


a = run(cpp_exe)
b = run(rs_exe)
bad, total = {}, {}
for i, l in enumerate(lines):
    screen, script = l.split(" ")[0], os.path.basename(l.split(" ")[1])[:-4]
    total[screen] = total.get(screen, 0) + 1
    x = a[i] if i < len(a) else None
    y = b[i] if i < len(b) else None
    if x != y:
        bad.setdefault(screen, []).append(script)
for s in total:
    if s in bad:
        print("%-28s %4d of %4d differ: %s" % (s, len(bad[s]), total[s], " ".join(bad[s][:6])))
print("%d scripts, %d differ, %d screens with a difference" % (len(lines), sum(len(v) for v in bad.values()), len(bad)))
