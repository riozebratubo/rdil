#!/usr/bin/env python3
"""Lists every place rdilc's emitter names a repeated block (`rep{n}`, `rep{0}`, `rep{}`):
the line and the text around each. For checking a change to how block copies are named.

    python rep_sites.py [path to emit/mod.rs]
"""
import io
import os
import re
import sys

here = os.path.dirname(os.path.abspath(__file__))
path = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "..", "..", "rdilc", "src", "emit", "mod.rs")
for i, line in enumerate(io.open(path, encoding="utf-8").read().split("\n"), 1):
    for m in re.finditer(r"rep\{(n|0|)\}", line):
        a, b = max(0, m.start() - 34), min(len(line), m.end() + 44)
        print("%5d  %s" % (i, line[a:b].replace("\\n", "|")))
