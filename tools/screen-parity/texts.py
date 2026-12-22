#!/usr/bin/env python3
"""One script through both runners with SCREEN_DETAIL=1: what every Text says after each
frame, side by side, from the first frame where the two differ. For a difference that is a
state (a counter, a flag shown in a label), not a pixel.

    python texts.py [--style <s>] <screen> <sNNNN> [frames=6]
"""
import os
import subprocess
import sys

from where import run_of

out_dir, cpp_exe, rs_exe, argv = run_of(sys.argv[1:])
screen, name = argv[0], argv[1]
show = int(argv[2]) if len(argv) > 2 else 6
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
shown = 0
for i in range(max(len(a), len(b))):
    x = a[i] if i < len(a) else ([], ["<no frame>"])
    y = b[i] if i < len(b) else ([], ["<no frame>"])
    if x[1] != y[1] or shown:
        print("frame %d after: %s" % (i + 1, "; ".join(x[0])))
        print("  dil : " + " | ".join(x[1]))
        print("  rdil: " + " | ".join(y[1]))
        shown += 1
        if shown >= show:
            break
if not shown:
    print("every Text says the same in %d frames" % len(a))
