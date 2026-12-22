#!/usr/bin/env python3
"""The native bodies of some files of a controls library, whole, each under its header.

    python tools/controls-dev/show.py [--dir <controls>] [--max <lines>] <file>...

<file> is a path under the controls folder (common/dial.dil) or a bare stem (dial), looked
up in every folder. --max leaves out the files with more native text than that. --dir
defaults to controls (controls; give from-dil/dil/controls for DIL's). Run from .
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from natives import bodies  # noqa: E402


def main():
    argv = sys.argv[1:]
    root, limit = "controls", 10 ** 9
    for flag in ("--dir", "--max"):
        if flag in argv:
            at = argv.index(flag)
            if flag == "--dir":
                root = argv[at + 1]
            else:
                limit = int(argv[at + 1])
            del argv[at:at + 2]
    paths = []
    for a in argv:
        if a.endswith(".dil") and os.path.exists(os.path.join(root, a)):
            paths.append(os.path.join(root, a))
            continue
        for d in sorted(os.listdir(root)):
            p = os.path.join(root, d, a + ".dil")
            if os.path.exists(p):
                paths.append(p)
    if not argv:
        for d, _, names in sorted(os.walk(root)):
            paths += [os.path.join(d, n) for n in sorted(names) if n.endswith(".dil")]
    for p in paths:
        text = open(p, encoding="utf-8").read()
        bs = bodies(text)
        if not bs or sum(b[2].count("\n") + 1 for b in bs) > limit:
            continue
        print("==== %s" % os.path.relpath(p, root).replace("\\", "/"))
        for line, head, body, _, _ in bs:
            print("%d: %s%s}" % (line, head, body))


if __name__ == "__main__":
    main()
