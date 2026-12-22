#!/usr/bin/env python3
"""The SCREEN_DETAIL log lines of both runners, frame by frame, for the frames where the
number of lines starting with `count` differs.

    python frame_log.py <screen> <sNNNN> <count> <prefix> [prefix ...]
"""
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
screen, name, count, prefixes = sys.argv[1], sys.argv[2], sys.argv[3], tuple(sys.argv[4:])
script = os.path.join(here, "out", "scripts", screen, name + ".txt")
feed = ("%s %s\n" % (screen, script)).encode()
env = dict(os.environ, SCREEN_DETAIL="1")


def frames(exe):
    out = subprocess.run([exe], input=feed, capture_output=True, env=env).stderr.decode("utf-8", "replace")
    result, cur = [], None
    for line in out.replace("\r", "").split("\n"):
        line = line.strip()
        if line.startswith("> frame"):
            cur = [line]
            result.append(cur)
        elif cur is not None and (line.startswith(prefixes) or line.startswith("> ")):
            cur.append(line[:150])
    return result


a = frames(os.path.join(here, "out", "cpp", "Release", "screen_run.exe"))
b = frames(os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe"))
for i, (x, y) in enumerate(zip(a, b)):
    if sum(l.startswith(count) for l in x) != sum(l.startswith(count) for l in y):
        print("---- frame %d DIL" % i)
        print("\n".join(x))
        print("---- frame %d rdil" % i)
        print("\n".join(y))
        break
else:
    print("no frame differs in", count)
