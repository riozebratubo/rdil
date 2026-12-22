#!/usr/bin/env python3
"""One script through both runners with SCREEN_DETAIL=1: for each frame, which items'
paint stamps moved on each side, as a row of marks in tree order (`.` neither, `d` DIL
only, `r` rdil only, `B` both). For seeing a repaint that comes a frame late, or twice.

    python stamps.py [--style <s>] <screen> <sNNNN> [frames=12]
"""
import os
import subprocess
import sys

from where import run_of

out_dir, cpp_exe, rs_exe, argv = run_of(sys.argv[1:])
screen, name = argv[0], argv[1]
many = int(argv[2]) if len(argv) > 2 else 12
script = os.path.join(out_dir, "scripts", screen, name + ".txt")
feed = ("%s %s\n" % (screen, script)).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def frames(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    res, stamps, ops = [], [], []
    for l in out.replace("\r", "").split("\n"):
        s = l.strip()
        if l.startswith("> "):
            ops.append(l[2:])
        elif s.startswith("stamp "):
            stamps.append(int(s[6:]))
        elif l.startswith("frame:"):
            res.append((list(ops), stamps))
            stamps, ops = [], []
    return res


a, b = frames(cpp_exe), frames(rs_exe)
for i in range(1, min(len(a), len(b), many + 1)):
    x, y, px, py = a[i][1], b[i][1], a[i - 1][1], b[i - 1][1]
    if not (len(x) == len(y) == len(px) == len(py)):
        print("frame %2d: the tree changed (%d / %d items)" % (i + 1, len(x), len(y)))
        continue
    row = "".join("B" if (x[j] != px[j] and y[j] != py[j]) else "d" if x[j] != px[j] else "r" if y[j] != py[j] else "." for j in range(len(x)))
    print("frame %2d: %s   %s" % (i + 1, row, "; ".join(o for o in a[i][0] if not o.startswith("frame"))[:60]))
