#!/usr/bin/env python3
"""Carries DIL's uncommitted changes to its controls over to controls/ (a three-way merge).

For each file of dil/controls that differs from DIL's HEAD: base is DIL's HEAD, theirs is
DIL's working file, ours is controls/<file>; `git merge-file` merges them. A file that
merges clean is written; one with conflicts is written with the markers (native bodies are
Rust here and C++ there, so a change inside or beside one is carried by hand).

    python tools/controls-dev/carry.py [--dil <path to the dil repo>] [--base <rev>] [--dry]

--base names the DIL commit the merge starts from (HEAD without it), and the files are those
that differ from it: for carrying changes DIL has committed since, where `--base <the commit
controls/ was last level with>` takes what came after it (changes already here merge clean).

Line endings: each controls file keeps the ones it had.
"""
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.normpath(os.path.join(HERE, "..", ".."))


def lf(b):
    return b.replace(b"\r\n", b"\n")


def main():
    args = sys.argv[1:]
    dil = os.path.normpath(os.path.join(RUST, "..", "dil"))
    if "--dil" in args:
        dil = args[args.index("--dil") + 1]
    dry = "--dry" in args
    base_rev = args[args.index("--base") + 1] if "--base" in args else "HEAD"
    names = subprocess.run(["git", "diff", "--name-only", base_rev, "--", "dil/controls"], cwd=dil,
                           capture_output=True, text=True).stdout.split()
    clean, conflicts, missing = [], [], []
    for name in names:
        rel = name[len("dil/controls/"):]
        ours_path = os.path.join(RUST, "controls", rel.replace("/", os.sep))
        if not os.path.exists(ours_path):
            missing.append(rel)
            continue
        shown = subprocess.run(["git", "show", base_rev + ":" + name], cwd=dil, capture_output=True)
        if shown.returncode != 0:      # new in DIL since the base: copied by hand
            missing.append(rel + " (not in the base)")
            continue
        base = lf(shown.stdout)
        theirs_path = os.path.join(dil, name.replace("/", os.sep))
        if not os.path.exists(theirs_path):     # gone from DIL since the base: taken out by hand
            missing.append(rel + " (deleted in DIL)")
            continue
        theirs = lf(open(theirs_path, "rb").read())
        raw = open(ours_path, "rb").read()
        crlf = b"\r\n" in raw
        ours = lf(raw)
        with tempfile.TemporaryDirectory() as tmp:
            paths = []
            for tag, data in (("ours", ours), ("base", base), ("theirs", theirs)):
                p = os.path.join(tmp, tag)
                open(p, "wb").write(data)
                paths.append(p)
            r = subprocess.run(["git", "merge-file", "-p", "-L", "rdil", "-L", "dil-base", "-L", "dil-now"] + paths,
                               capture_output=True)
        merged = r.stdout
        (conflicts if r.returncode != 0 else clean).append(rel)
        if not dry and merged != ours:
            open(ours_path, "wb").write(merged.replace(b"\n", b"\r\n") if crlf else merged)
    print("clean:", len(clean))
    print("conflicts:", len(conflicts))
    for c in conflicts:
        print("   ", c)
    for m in missing:
        print("missing here:", m)


if __name__ == "__main__":
    main()
