#!/usr/bin/env python3
"""R8, run once: the file-level `native { }` blocks of controls that hold nothing but
C++ `#include` lines go. Rust bodies name the runtime by its paths (`rdil_ui::popup::...`),
so there is nothing to include. A block with anything else in it is left for the hand.

    python tools/controls-dev/port/includes.py        (from the repository's root)
"""
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
CONTROLS = os.path.normpath(os.path.join(HERE, "..", "..", "..", "controls"))
BLOCK = re.compile(r'^native \{\n(?:#include [<"][^>"\n]+[>"][^\n]*\n)+\}\n\n?', re.M)


def main():
    files = blocks = 0
    for d, _, names in sorted(os.walk(CONTROLS)):
        for n in sorted(names):
            if not n.endswith(".dil"):
                continue
            p = os.path.join(d, n)
            s = open(p, encoding="utf-8").read()
            t, k = BLOCK.subn("", s)
            if k:
                with open(p, "w", encoding="utf-8", newline="\n") as f:
                    f.write(t)
                files += 1
                blocks += k
    print("%d include-only blocks out of %d files" % (blocks, files))


if __name__ == "__main__":
    main()
