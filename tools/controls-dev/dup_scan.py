#!/usr/bin/env python3
"""Looks for blocks a merge put into controls/ twice: after carry.py (or a carry_*.py), a
piece that was already here a few lines from where DIL has it -- put there by hand -- can
be taken for new and merged in again, and nothing fails until two handlers collide (or,
for a property or an element, at all).

For each file of controls/ that git says is changed: every run of three lines (blank
lines, lone braces and comments left out) that is here more often than in DIL's file of
the same name, and in DIL's at least once (what is only here is a Rust body).

    python tools/controls-dev/dup_scan.py [--dil <path to the dil repo>] [--all]

--all looks at every file, changed or not. Prints nothing when there is nothing.
"""
import collections
import io
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.normpath(os.path.join(HERE, "..", ".."))


def triples(path):
    lines = [l.strip() for l in io.open(path, encoding="utf-8", newline="").read().replace("\r\n", "\n").split("\n")]
    kept = [(i + 1, l) for i, l in enumerate(lines) if l and l not in ("}", "{", "})", "};") and not l.startswith("//")]
    count, where = collections.Counter(), {}
    for k in range(len(kept) - 2):
        key = (kept[k][1], kept[k + 1][1], kept[k + 2][1])
        count[key] += 1
        where.setdefault(key, []).append(kept[k][0])
    return count, where


def main():
    args = sys.argv[1:]
    dil = os.path.normpath(os.path.join(RUST, "..", "dil"))
    if "--dil" in args:
        dil = args[args.index("--dil") + 1]
    theirs = os.path.join(dil, "dil", "controls")
    ours = os.path.join(RUST, "controls")
    if "--all" in args:
        names = [os.path.relpath(os.path.join(d, f), ours).replace(os.sep, "/")
                 for d, _, fs in os.walk(ours) for f in fs if f.endswith(".dil")]
    else:
        out = subprocess.run(["git", "status", "--short", "controls"], cwd=RUST, capture_output=True, text=True).stdout
        names = [l[3:].replace("controls/", "", 1) for l in out.split("\n") if l.strip().endswith(".dil")]
    bad = 0
    for rel in sorted(names):
        a, b = os.path.join(ours, rel.replace("/", os.sep)), os.path.join(theirs, rel.replace("/", os.sep))
        if not os.path.exists(a) or not os.path.exists(b):
            continue
        here, where = triples(a)
        there, _ = triples(b)
        twice = sorted((where[k][-1], k) for k in here if there.get(k, 0) >= 1 and here[k] > there[k])
        if twice:
            bad += 1
            print("%s: %d repeated runs, the first at line %d: %s" % (rel, len(twice), twice[0][0], twice[0][1][0][:90]))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
