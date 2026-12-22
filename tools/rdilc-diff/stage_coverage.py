#!/usr/bin/env python3
"""How much of the repo each of dilc's sema passes touches (DECISIONS.md D14, stage
dumps).

For every .dil file, runs dilc's `--dump-stage` at each named pass and at the one before,
and counts the files whose dump the pass changed. A pass that changes few files is weakly
covered by `parse_diff.py --mode load --stage <pass>`; the files it lists are the ones to
look at.

    python tools/rdilc-diff/stage_coverage.py <pass> [<pass>...] [--from N] [--limit N] [--list]

The pass before the first is the plain load (`--dump-load`).
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import parse_diff  # noqa: E402  (files(), run(), DILC, REPO)


def main():
    args = sys.argv[1:]
    limit = None
    start = 0
    show = False
    passes = []
    i = 0
    while i < len(args):
        if args[i] == "--from":
            start = int(args[i + 1])
            i += 2
        elif args[i] == "--limit":
            limit = int(args[i + 1])
            i += 2
        elif args[i] == "--list":
            show = True
            i += 1
        else:
            passes.append(args[i])
            i += 1
    if not passes:
        sys.exit(__doc__)
    opts = ["--controls", "dil/controls", "--style", "material"]
    changed = {p: [] for p in passes}
    for n, path in enumerate(parse_diff.files([parse_diff.REPO])):
        if n < start:
            continue
        if limit is not None and n >= start + limit:
            break
        rel = os.path.relpath(path, parse_diff.REPO).replace(os.sep, "/")
        before = parse_diff.run([parse_diff.DILC, "--dump-load", rel] + opts)
        for p in passes:
            after = parse_diff.run([parse_diff.DILC, "--dump-stage", p, rel] + opts)
            if after != before:
                changed[p].append(rel)
            before = after
    for p in passes:
        print("%-28s %5d files changed" % (p, len(changed[p])))
        if show:
            for rel in changed[p][:20]:
                print("    " + rel)


if __name__ == "__main__":
    main()
