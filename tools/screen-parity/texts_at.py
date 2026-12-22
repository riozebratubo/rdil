#!/usr/bin/env python3
"""What every Text says in frames FROM..TO of one script, on both sides, side by side,
whether or not they differ (texts.py shows only from the first difference).

    python texts_at.py [--style <s>] <screen> <script> <from> <to> [<last n texts>]

`last n texts`: only the last n texts of each frame (a screen's own status labels sit at
its end). Frames count from 1, as texts.py's do.
"""
import os
import subprocess
import sys

from where import run_of

out_dir, cpp_exe, rs_exe, argv = run_of(sys.argv[1:])
screen, name, lo, hi = argv[0], argv[1], int(argv[2]), int(argv[3])
last = int(argv[4]) if len(argv) > 4 else 0
script = os.path.join(out_dir, "scripts", screen, name + ".txt")
feed = ("%s %s\n" % (screen, script)).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def frames(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    res, ops, texts = [], [], []
    for l in out.replace("\r", "").split("\n"):
        if l.startswith("> "):
            ops.append(l[2:])
        elif l.strip().startswith("text "):
            texts.append(l.strip()[5:])
        elif l.startswith("frame:"):
            res.append((list(ops), list(texts)))
            ops, texts = [], []
    return res


a, b = frames(cpp_exe), frames(rs_exe)
for i in range(lo - 1, min(hi, max(len(a), len(b)))):
    x = a[i] if i < len(a) else ([], ["<no frame>"])
    y = b[i] if i < len(b) else ([], ["<no frame>"])
    tx, ty = (x[1][-last:], y[1][-last:]) if last else (x[1], y[1])
    print("frame %d after: %s" % (i + 1, "; ".join(op for op in x[0] if op != "fast")))
    print("  dil : " + " | ".join(tx))
    if ty != tx:
        print("  rdil: " + " | ".join(ty))
