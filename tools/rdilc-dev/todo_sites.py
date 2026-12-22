#!/usr/bin/env python3
"""Every refusal site of rdilc's emitter (`self.todo(...)`), with the lines that lead to
it: what a census of what rdilc does not emit reads.

    python todo_sites.py [file.rs ...] [--before=3] [--from=N] [--to=M]

--from / --to number the sites over the whole set, to read it in parts.
"""
import glob
import os
import re
import sys

here = os.path.dirname(os.path.abspath(__file__))
emit = os.path.join(here, "..", "..", "rdilc", "src", "emit")
opt = dict(a[2:].split("=") for a in sys.argv[1:] if a.startswith("--"))
names = [a for a in sys.argv[1:] if not a.startswith("--")]
before, lo, hi = int(opt.get("before", 3)), int(opt.get("from", 1)), int(opt.get("to", 10**6))
paths = [os.path.join(emit, n) for n in names] or sorted(glob.glob(os.path.join(emit, "*.rs")))
n = 0
for p in paths:
    lines = open(p, encoding="utf-8").read().split("\n")
    shown = -1
    for i, l in enumerate(lines):
        if not re.search(r"\.todo\(", l):
            continue
        n += 1
        if not lo <= n <= hi:
            continue
        at = l.index(".todo(")
        print("#%d %s:%d" % (n, os.path.basename(p), i + 1))
        for j in range(max(shown + 1, i - before), i):
            s = lines[j].strip()
            if s and not s.startswith("//"):
                print("    " + s[:130])
        print("  > " + l[max(0, at - 90):at + 150].strip())
        shown = i
print("%d sites" % n)
