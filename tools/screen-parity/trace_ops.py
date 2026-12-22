#!/usr/bin/env python3
"""As trace.py, but prints the script's operations up to where the two runners part, then
how many draw-list lines each has in that frame and the first of each that differ.

    python trace_ops.py <screen> <sNNNN> [ops=25] [screens,to,run,first]
"""
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
screen, name = sys.argv[1], sys.argv[2]
keep = int(sys.argv[3]) if len(sys.argv) > 3 else 25
script = os.path.join(here, "out", "scripts", screen, name + ".txt")
feed = ("%s %s\n" % (screen, script)).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def run(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    return [l for l in out.replace("\r", "").split("\n") if l]


a = run(os.path.join(here, "out", "cpp", "Release", "screen_run.exe"))
b = run(os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe"))
for i in range(max(len(a), len(b))):
    x = a[i] if i < len(a) else "<nothing>"
    y = b[i] if i < len(b) else "<nothing>"
    if x == y:
        continue
    ops = [l for l in a[:i] if l.startswith("> ")]
    print("\n".join(ops[-keep:]))

    def rest(lines):
        out = []
        for l in lines[i:]:
            if l.startswith("> "):
                break
            out.append(l)
        return out

    for who, lines in (("dil", rest(a)), ("rdil", rest(b))):
        print("--- %s: %d lines left in this frame" % (who, len(lines)))
        print("\n".join(lines[:6]))
        print("\n".join(l for l in lines if l.startswith(("cmd", "frame", "caches"))))
    sys.exit(1)
print("the same: %d lines" % len(a))
