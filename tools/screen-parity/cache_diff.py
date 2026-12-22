#!/usr/bin/env python3
"""One script through both runners with SCREEN_DETAIL=1: where the paint caches'
bookkeeping parts. Two reports:

  - the first frame in which an item's paint stamp moved on one side and not on the other
    (`d` / `r`: it was marked to repaint since the frame before), with the tree;
  - failing that, the first frame whose items differ in which hold a cache (`D` / `R`).

    python cache_diff.py [--style <s>] <screen> <sNNNN> [caches]

`caches` skips the first report. Each line is an item at its depth with its frame (px)
and what a Text says. For a difference where the picture may well be the same.
"""
import os
import struct
import subprocess
import sys

from where import run_of

out_dir, cpp_exe, rs_exe, argv = run_of(sys.argv[1:])
screen, name = argv[0], argv[1]
only_caches = len(argv) > 2 and argv[2] == "caches"
script = os.path.join(out_dir, "scripts", screen, name + ".txt")
feed = ("%s %s\n" % (screen, script)).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def frames(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    res, items, ops = [], [], []
    for l in out.replace("\r", "").split("\n"):
        s = l.strip()
        if l.startswith("> "):
            ops.append(l[2:])
        elif s.startswith("item "):
            # depth, frame, cached, text, stamp
            items.append([len(l) - len(l.lstrip()), s[5:], False, "", 0])
        elif s == "cache" and items:
            items[-1][2] = True
        elif s.startswith("stamp ") and items:
            items[-1][4] = int(s[6:])
        elif s.startswith("text ") and items:
            items[-1][3] = s[5:]
        elif l.startswith("frame:"):
            res.append((list(ops), items))
            items, ops = [], []
    return res


def px(h):
    return struct.unpack(">f", bytes.fromhex(h))[0]


def show(i, ops, x, y, mx, my, tags):
    print("frame %d, after: %s" % (i + 1, "; ".join(ops)))
    for j in range(max(len(x), len(y))):
        p = x[j] if j < len(x) else None
        q = y[j] if j < len(y) else None
        k = p or q
        f = " ".join("%.1f" % px(h) for h in k[1].split())
        print("%s%s %s%s  %s" % (tags[0] if mx(p, j) else " ", tags[1] if my(q, j) else " ", " " * k[0], f, k[3]))


a, b = frames(cpp_exe), frames(rs_exe)
n = min(len(a), len(b))
if not only_caches:
    for i in range(1, n):
        x, y, px_, py_ = a[i][1], b[i][1], a[i - 1][1], b[i - 1][1]
        if not (len(x) == len(y) == len(px_) == len(py_)):
            continue   # the tree changed: stamps of new items say nothing
        dx = [x[j][4] != px_[j][4] for j in range(len(x))]
        dy = [y[j][4] != py_[j][4] for j in range(len(y))]
        if dx != dy:
            show(i, a[i][0], x, y, lambda p, j: dx[j], lambda q, j: dy[j], "dr")
            sys.exit(1)
for i in range(n):
    x, y = a[i][1], b[i][1]
    if [k[2] for k in x] != [k[2] for k in y] or len(x) != len(y):
        show(i, a[i][0], x, y, lambda p, j: p and p[2], lambda q, j: q and q[2], "DR")
        sys.exit(1)
print("the same stamps moved and the same caches in %d frames" % n)
