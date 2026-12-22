#!/usr/bin/env python3
"""The first op of a draw script after which DIL and rdil differ (run.ps1's runners): runs
both on longer and longer prefixes of the script and prints the op where the lines part,
with both lines.

    python first_diff.py <script.txt>
"""
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
CPP = os.path.join(HERE, "out", "cpp", "Release", "draw_run.exe")
RUST = os.path.join(HERE, "..", "..", "target", "release", "examples", "draw_run.exe")


def run(exe, path):
    p = subprocess.run([exe], input=path + "\n", capture_output=True, text=True)
    return p.stdout.strip().split(" ", 1)[-1]


def main():
    lines = open(sys.argv[1]).read().splitlines()
    tmp = os.path.join(tempfile.gettempdir(), "draw_bisect.txt")
    lo, hi = 1, len(lines)
    def differs(n):
        with open(tmp, "w", newline="\n") as f:
            f.write("\n".join(lines[:n]) + "\n")
        return run(CPP, tmp) != run(RUST, tmp)
    if not differs(hi):
        print("the whole script agrees")
        return
    while lo < hi:
        mid = (lo + hi) // 2
        if differs(mid):
            hi = mid
        else:
            lo = mid + 1
    differs(lo)
    print("first differing op: line %d: %s" % (lo, lines[lo - 1]))
    print("DIL : " + run(CPP, tmp))
    print("rdil: " + run(RUST, tmp))


if __name__ == "__main__":
    main()
