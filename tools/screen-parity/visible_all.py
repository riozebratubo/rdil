"""Every differing script of a controls.ps1 run, sorted into what would look different and
what would not (visible_diff.py stops at a screen's first): by quads on the screen, frame by
frame, rounded to 0.01 px. Scripts run side by side.

    python visible_all.py out/controls/material2 [screen ...]
"""
import collections
import os
import struct
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

here = os.path.dirname(os.path.abspath(__file__))
work = os.path.join(here, sys.argv[1])
style = os.path.basename(work.rstrip("/\\"))
CXX = os.path.join(work, "cpp", "Release", "screen_run.exe")
RS = os.path.join(here, "..", "..", "target", "screen-parity-controls", "release", "screen_run_%s.exe" % style)
lines = [l for l in open(os.path.join(work, "list.txt")).read().splitlines() if len(sys.argv) < 3 or l.split()[0] in sys.argv[2:]]


def real(h):
    return struct.unpack(">f", bytes.fromhex(h))[0]


def run(exe, feed, detail=False):
    env = dict(os.environ, **({"SCREEN_DETAIL": "1"} if detail else {}))
    r = subprocess.run([os.path.abspath(exe)], input=feed + "\n", capture_output=True, text=True, env=env, errors="replace")
    return (r.stderr if detail else r.stdout).splitlines()


def frames(ls):
    out, size, quad, seen = [], (1e9, 1e9), [], []
    for l in ls:
        l = l.strip()
        if l.startswith("> frame "):
            w = l.split()
            size = (float(w[2]), float(w[3]))
        elif l.startswith("v "):
            v = l.split()
            quad.append((real(v[1]), real(v[2]), v[5]))
            if len(quad) == 4:
                xs, ys = [q[0] for q in quad], [q[1] for q in quad]
                if max(xs) > 0 and min(xs) < size[0] and max(ys) > 0 and min(ys) < size[1]:
                    seen.append(quad)
                quad = []
        elif l.startswith("frame:"):
            out.append(seen)
            quad, seen = [], []
    return out


def near(p, q):
    return all(abs(a[0] - b[0]) < 0.01 and abs(a[1] - b[1]) < 0.01 and a[2] == b[2] for a, b in zip(p, q))


def look(line):
    """(screen, script, frames that look different, frames, the first quad only one has)"""
    a, b = frames(run(CXX, line, True)), frames(run(RS, line, True))
    n, first = abs(len(a) - len(b)), None
    for i, (x, y) in enumerate(zip(a, b)):
        if len(x) != len(y) or not all(map(near, x, y)):
            n += 1
            if first is None:
                at = next((k for k, (p, q) in enumerate(zip(x, y)) if not near(p, q)), min(len(x), len(y)))
                first = (i, len(x), len(y), x[at][0] if at < len(x) else None, y[at][0] if at < len(y) else None)
    return line.split()[0], os.path.basename(line.split()[1]), n, len(a), first


a, b = run(CXX, "\n".join(lines)), run(RS, "\n".join(lines))
bad = [l for l, x, y in zip(lines, a, b) if x != y]
same, differ = collections.Counter(), collections.defaultdict(list)
with ThreadPoolExecutor(4) as pool:
    for r in pool.map(look, bad):
        if r[2]:
            differ[r[0]].append(r)
        else:
            same[r[0]] += 1
print("%s: %d of %d scripts differ; %d look the same: %s" % (style, len(bad), len(lines), sum(same.values()), dict(same)))
for s, rs in differ.items():
    print("  %s: %d look different" % (s, len(rs)))
    for r in rs[:3]:
        print("     %s: %d of %d frames; first (frame, DIL's quads, rdil's, DIL's, rdil's): %s" % (r[1], r[2], r[3], r[4]))
