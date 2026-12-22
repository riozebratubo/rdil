#!/usr/bin/env python3
"""Which earlier script of the last run makes a later one differ: runs one earlier script
and then the target in one process, for each earlier script in turn.

    python carry.py <earlier-screen> <screen> <sNNNN>
"""
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
lines = [l for l in open(os.path.join(here, "out", "list.txt")).read().split("\n") if l]
earlier = [l for l in lines if l.split(" ")[0] == sys.argv[1]]
target = "%s %s" % (sys.argv[2], os.path.join(here, "out", "scripts", sys.argv[2], sys.argv[3] + ".txt"))
exes = (os.path.join(here, "out", "cpp", "Release", "screen_run.exe"), os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe"))


def last(exe, feed):
    out = subprocess.run([exe], input=("\n".join(feed) + "\n").encode(), capture_output=True).stdout
    return out.decode("utf-8", "replace").replace("\r", "").strip().split("\n")


for exe, who in zip(exes, ("dil", "rdil")):
    print(who, "alone:", last(exe, [target])[-1])
for e in earlier:
    a, b = (last(x, [e, target])[-1] for x in exes)
    if a != b:
        alone = [last(x, [target])[-1] for x in exes]
        print("after", os.path.basename(e)[:-4], "dil", a, "rdil", b, "(dil changed)" if a != alone[0] else "", "(rdil changed)" if b != alone[1] else "")
        sys.exit(1)
print("no single earlier script makes it differ")
