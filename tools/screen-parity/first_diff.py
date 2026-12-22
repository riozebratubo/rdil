"""Which scripts of a run.ps1 work folder differ, a screen, and the first line where each does.

    python first_diff.py [work=out] [lines=6]
    python first_diff.py out/controls/simple      (controls.ps1 -Work out\\controls)
"""
import collections
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
work = os.path.join(here, sys.argv[1] if len(sys.argv) > 1 else "out")
show = int(sys.argv[2]) if len(sys.argv) > 2 else 6
scripts = open(os.path.join(work, "list.txt")).read().splitlines()
CXX = os.path.join(work, "cpp", "Release", "screen_run.exe")
RS = os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe")
if "controls" in os.path.basename(os.path.dirname(work.rstrip("/\\"))):
    RS = os.path.join(here, "..", "..", "target", "screen-parity-controls", "release", "screen_run_%s.exe" % os.path.basename(work.rstrip("/\\")))


def run(exe, lines, detail=False):
    env = dict(os.environ, **({"SCREEN_DETAIL": "1"} if detail else {}))
    r = subprocess.run([os.path.abspath(exe)], input="\n".join(lines) + "\n", capture_output=True, text=True, env=env, errors="replace")
    return r.stdout.splitlines(), r.stderr.splitlines()


a, b = run(CXX, scripts)[0], run(RS, scripts)[0]
bad, count = collections.defaultdict(list), collections.Counter()
for line, x, y in zip(scripts, a, b):
    count[line.split()[0]] += 1
    if x != y:
        bad[line.split()[0]].append(line)
# Each is run again by itself: the glyphs a process has drawn share one texture, so where a
# glyph is in it -- which the hash covers -- depends on the screens before.
for s in count:
    again = [l for l in bad[s][:3] if run(CXX, [l])[0] != run(RS, [l])[0]]
    if bad[s]:
        print(f"{s}: {len(bad[s])} of {count[s]} differ" + ("" if again else ", and none by itself"))
    bad[s] = again
print(len(a), "from DIL,", len(b), "from rdil,", len(scripts), "scripts")
for s, lines in bad.items():
    if not lines:
        continue
    print(f"== {s}")
    # (a stamp counts from when the program began: never the same number on both sides)
    x, y = ([l for l in run(exe, lines[:1], True)[1] if not l.strip().startswith("stamp ")] for exe in (CXX, RS))
    # what is where and what it says, without what was cached or how it was drawn (a cached
    # drawing holds what is off the screen too)
    laid = [[l.strip() for l in side if l.strip().startswith(("item ", "text ", "> "))] for side in (x, y)]
    print("   ", "only the drawing differs" if laid[0] == laid[1] else "LAYOUT OR TEXT differs: " + next((f"{p[:90]} | {q[:90]}" for p, q in zip(*laid) if p != q), "more of one"))
    at = next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), min(len(x), len(y)))
    print(f"== {s} {os.path.basename(lines[0].split()[1])}: line {at} of {len(x)} / {len(y)}")
    for k in range(max(0, at - 3), min(at + show, len(x), len(y))):
        print("  C " + x[k][:220])
        if x[k] != y[k]:
            print("  R " + y[k][:220])
