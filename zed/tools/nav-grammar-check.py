#!/usr/bin/env python3
"""Runs tree-sitter-dilnav over every .nav in the repository (git ls-files,
outside build/) and its corpus tests (zed/tree-sitter-dilnav/test/corpus).

    python zed/tools/nav-grammar-check.py

A file with an ERROR or MISSING node fails, unless dilc itself refuses it as
syntax: the formatter's fixtures tests/tooling-format-lint/format-cases/routes.*.nav
write `route home -> HomePage` without its `()` on purpose (dilc: "expected '('
after the route's name"), and the grammar agrees with dilc there.
Requires `npm install` in zed/ (the tree-sitter CLI) and a C compiler on PATH.
"""
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
GRAMMAR = os.path.join(ROOT, "zed", "tree-sitter-dilnav")
NOT_NAV = {"tests/tooling-format-lint/format-cases/routes.in.nav", "tests/tooling-format-lint/format-cases/routes.out.nav"}


def main():
    out = subprocess.run(["git", "ls-files", "*.nav"], cwd=ROOT, capture_output=True, text=True).stdout
    rel = [p for p in out.split("\n") if p and not p.startswith("build/")]
    listing = os.path.join(GRAMMAR, ".corpus-files.txt")
    with open(listing, "w") as f:
        f.write("\n".join(os.path.join(ROOT, p) for p in rel))
    npx = "npx.cmd" if os.name == "nt" else "npx"
    run = subprocess.run([npx, "tree-sitter", "parse", "-q", "--paths", listing], cwd=GRAMMAR,
                         capture_output=True, text=True, encoding="utf8", errors="replace")
    bad = set()
    for line in (run.stdout + run.stderr).split("\n"):
        m = re.match(r"(.*?)\s+Parse:.*?\((ERROR|MISSING)", line)
        if m:
            bad.add(os.path.relpath(m.group(1).strip(), ROOT).replace("\\", "/"))
    fails = 0
    for p in sorted(bad):
        expected = p in NOT_NAV
        print(("ok   (dilc refuses it too) " if expected else "FAIL ") + p)
        fails += 0 if expected else 1
    missing = sorted(NOT_NAV - bad)
    for p in missing:
        if p in rel:
            print("FAIL %s parsed clean, but dilc refuses it as syntax" % p)
            fails += 1
    test = subprocess.run([npx, "tree-sitter", "test"], cwd=GRAMMAR, capture_output=True, text=True,
                          encoding="utf8", errors="replace")
    m = re.search(r"successful parses: (\d+); failed parses: (\d+)", test.stdout + test.stderr)
    ok_tests = test.returncode == 0
    print("corpus tests: %s%s" % ("ok" if ok_tests else "FAIL", " (%s passed)" % m.group(1) if m else ""))
    fails += 0 if ok_tests else 1
    print("%d .nav file(s), %d with an ERROR node (%d expected); %d failure(s)" %
          (len(rel), len(bad), len(bad & NOT_NAV), fails))
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
