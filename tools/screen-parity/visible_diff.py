"""Whether two drawings that differ would look different: for each script that differs, the
quads that reach the screen, frame by frame, by where they are and their colour -- not where
their glyph is in the texture, what was cached, or what was drawn below the edge.

    python visible_diff.py <work folder> [screen ...]
"""
import collections
import os
import struct
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
work = os.path.join(here, sys.argv[1])
CXX = os.path.join(work, "cpp", "Release", "screen_run.exe")
RS = os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe")
style = os.path.basename(work.rstrip("/\\"))
if os.path.basename(os.path.dirname(work.rstrip("/\\"))) == "controls":
    RS = os.path.join(here, "..", "..", "target", "screen-parity-controls", "release", "screen_run_%s.exe" % style)
real = lambda h: struct.unpack(">f", bytes.fromhex(h))[0]


def run(exe, line, detail):
    env = dict(os.environ, **({"SCREEN_DETAIL": "1"} if detail else {}))
    r = subprocess.run([os.path.abspath(exe)], input=line + "\n", capture_output=True, text=True, env=env, errors="replace")
    return r.stderr.splitlines() if detail else r.stdout


def frames(lines):
    out, size, quad, seen = [], (1e9, 1e9), [], collections.Counter()
    for l in lines:
        l = l.strip()
        if l.startswith("> frame "):
            w = l.split()
            size = (float(w[2]), float(w[3]))
        elif l.startswith("v "):
            v = l.split()
            quad.append((round(real(v[1]), 2), round(real(v[2]), 2), v[5]))
            if len(quad) == 4:
                xs, ys = [q[0] for q in quad], [q[1] for q in quad]
                if max(xs) > 0 and min(xs) < size[0] and max(ys) > 0 and min(ys) < size[1]:
                    seen[tuple(quad)] += 1
                quad = []
        elif l.startswith("frame:"):
            out.append(seen)
            quad, seen = [], collections.Counter()
    return out


by = collections.defaultdict(list)
for l in open(os.path.join(work, "list.txt")).read().splitlines():
    if len(sys.argv) < 3 or l.split()[0] in sys.argv[2:]:
        by[l.split()[0]].append(l)
for s, lines in by.items():
    for l in lines:
        if run(CXX, l, False) == run(RS, l, False):
            continue
        a, b = frames(run(CXX, l, True)), frames(run(RS, l, True))
        bad = [i for i, (x, y) in enumerate(zip(a, b)) if x != y]
        print(f"{s} {os.path.basename(l.split()[1])}: {len(bad)} of {len(a)} frames look different" if bad else f"{s} {os.path.basename(l.split()[1])}: looks the same")
        if bad:
            x, y = a[bad[0]], b[bad[0]]
            print("   frame", bad[0], "only DIL:", list((x - y).items())[:2], " only rdil:", list((y - x).items())[:2])
        break
