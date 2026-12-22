"""One parity script run by both runners with SCREEN_DETAIL, and the lines around the first
place they differ -- `before` lines of context ahead of it, which first_diff.py keeps to 3.

    python diff_context.py <work> <screen> <script> [before=40] [after=12]
    python diff_context.py out/controls/materialp fields1 s0000.txt 60
"""
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
work = os.path.join(here, sys.argv[1])
screen, script = sys.argv[2], sys.argv[3]
before = int(sys.argv[4]) if len(sys.argv) > 4 else 40
after = int(sys.argv[5]) if len(sys.argv) > 5 else 12
style = os.path.basename(work.rstrip("/\\"))
cxx = os.path.join(work, "cpp", "Release", "screen_run.exe")
rs = os.path.join(here, "..", "..", "target", "screen-parity-controls", "release", "screen_run_%s.exe" % style)
line = next(l for l in open(os.path.join(work, "list.txt")).read().splitlines()
            if l.split()[0] == screen and os.path.basename(l.split()[1]) == script)


def run(exe):
    env = dict(os.environ, SCREEN_DETAIL="1")
    r = subprocess.run([os.path.abspath(exe)], input=line + "\n", capture_output=True, text=True, env=env,
                       errors="replace")
    return [l for l in r.stderr.splitlines() if not l.strip().startswith("stamp ")]


x, y = run(cxx), run(rs)
at = next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), min(len(x), len(y)))
print(f"first difference at line {at} of {len(x)} / {len(y)}")
for k in range(max(0, at - before), min(at + after, len(x), len(y))):
    print(("  " if x[k] == y[k] else "C ") + x[k][:200])
    if x[k] != y[k]:
        print("R " + y[k][:200])
