#!/usr/bin/env python3
"""Both runners' DRAW_DETAIL output for one script, side by side where they differ (the
lines first_diff.py points at): vertices, passes and variant parameters at each dump.

    python detail.py <script.txt> [max lines]
"""
import os
import subprocess
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
CPP = os.path.join(HERE, "out", "cpp", "Release", "draw_run.exe")
RUST = os.path.join(HERE, "..", "..", "target", "release", "examples", "draw_run.exe")


def lines(exe, path):
    env = dict(os.environ, DRAW_DETAIL="1")
    p = subprocess.run([exe], input=path + "\n", capture_output=True, text=True, env=env)
    return p.stderr.splitlines()


def num(s):
    try:
        return struct.unpack("f", struct.pack("f", float(s)))[0]
    except (ValueError, OverflowError):
        return s


def main():
    path = os.path.abspath(sys.argv[1])
    most = int(sys.argv[2]) if len(sys.argv) > 2 else 20
    a, b = lines(CPP, path), lines(RUST, path)
    shown = 0
    for i in range(max(len(a), len(b))):
        x = a[i] if i < len(a) else "<none>"
        y = b[i] if i < len(b) else "<none>"
        # numbers compared as numbers: the two print a float's shortest form differently
        if [num(t) for t in x.split()] == [num(t) for t in y.split()]:
            continue
        print("%5d DIL : %s" % (i, x))
        print("      rdil: %s" % y)
        shown += 1
        if shown >= most:
            break
    print("%d DIL lines, %d rdil lines" % (len(a), len(b)))


if __name__ == "__main__":
    main()
