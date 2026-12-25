#!/usr/bin/env python3
"""Where each file of controls came from (DECISIONS D58).

controls is a fork of dil/controls (D4): copied once, its native bodies rewritten in
Rust, and from then on the two change separately. controls/ORIGIN.txt says, a line a
file, the DIL commit that was checked out when it was copied and the SHA-1 of the DIL
source as it was then (the working tree's: DIL had uncommitted changes), so a later fix
to a DIL control can be found and carried over by hand.

    python tools/controls-dev/origin.py copy            copies dil/controls -> controls (refuses
                                                        when controls exists) and writes ORIGIN.txt
    python tools/controls-dev/origin.py check           the DIL files that changed since they were
                                                        copied, the new ones and the ones that went
    python tools/controls-dev/origin.py diff <file>     what changed in DIL's <file> since (git diff from
                                                        the recorded commit; says so when the copy was
                                                        of an uncommitted file)
    python tools/controls-dev/origin.py mark <file>...  the fix is carried over: record DIL's <file> as
                                                        it is now

<file> is a path under the controls folder, for example common/menu.dil. Run from .
"""
import hashlib
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.normpath(os.path.join(HERE, "..", ".."))
REPO = os.path.normpath(os.path.join(RUST, ".."))
# DIL beside this repository in a folder of its own (../dil is its repository, with
# dil/controls in it), where it once was this repository's parent.
if not os.path.isdir(os.path.join(REPO, "dil", "controls")) and os.path.isdir(os.path.join(REPO, "dil", "dil", "controls")):
    REPO = os.path.join(REPO, "dil")
SRC = os.path.join(REPO, "dil", "controls")
DST = os.path.join(RUST, "controls")
ORIGIN = os.path.join(DST, "ORIGIN.txt")
HEAD = ("# Where each file of controls was copied from: tools/controls-dev/origin.py (DECISIONS D58).\n"
        "# <file>\\t<DIL commit checked out then>\\t<SHA-1 of dil/controls/<file> as it was then>\n")


def sha(path):
    # (line endings left out of it: a checkout may change them)
    return hashlib.sha1(open(path, "rb").read().replace(b"\r\n", b"\n")).hexdigest()


def commit():
    r = subprocess.run(["git", "rev-parse", "HEAD"], cwd=REPO, capture_output=True, text=True)
    return r.stdout.strip() or "unknown"


def files(root):
    out = []
    for d, _, names in os.walk(root):
        for n in names:
            if n.endswith(".dil"):
                out.append(os.path.relpath(os.path.join(d, n), root).replace("\\", "/"))
    return sorted(out)


def read():
    rec = {}
    for line in open(ORIGIN, encoding="utf-8"):
        if line.startswith("#") or not line.strip():
            continue
        f, c, h = line.rstrip("\n").split("\t")
        rec[f] = (c, h)
    return rec


def write(rec):
    with open(ORIGIN, "w", encoding="utf-8", newline="\n") as f:
        f.write(HEAD)
        for k in sorted(rec):
            f.write("%s\t%s\t%s\n" % (k, rec[k][0], rec[k][1]))


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "check"
    if cmd == "copy":
        if os.path.exists(DST):
            sys.exit("controls is there already: the copy is made once (D4)")
        at = commit()
        rec = {}
        for f in files(SRC):
            to = os.path.join(DST, f)
            os.makedirs(os.path.dirname(to), exist_ok=True)
            shutil.copyfile(os.path.join(SRC, f), to)
            rec[f] = (at, sha(os.path.join(SRC, f)))
        write(rec)
        print("copied %d files from dil/controls at %s" % (len(rec), at[:12]))
    elif cmd == "check":
        rec = read()
        now = set(files(SRC))
        changed = [f for f in sorted(now & set(rec)) if sha(os.path.join(SRC, f)) != rec[f][1]]
        for f in changed:
            print("changed  %s  (since %s)" % (f, rec[f][0][:12]))
        for f in sorted(now - set(rec)):
            print("new      %s" % f)
        for f in sorted(set(rec) - now):
            print("gone     %s" % f)
        print("%d of %d files changed in dil/controls since they were copied" % (len(changed), len(rec)))
        sys.exit(1 if changed or now != set(rec) else 0)
    elif cmd == "diff":
        rec = read()
        for f in sys.argv[2:]:
            c, h = rec[f]
            then = subprocess.run(["git", "show", "%s:dil/controls/%s" % (c, f)], cwd=REPO, capture_output=True)
            if then.returncode == 0 and hashlib.sha1(then.stdout.replace(b"\r\n", b"\n")).hexdigest() != h:
                print("(%s was copied with changes not committed at %s: the diff below starts from the commit)" % (f, c[:12]))
            subprocess.run(["git", "--no-pager", "diff", c, "--", "dil/controls/" + f], cwd=REPO)
    elif cmd == "mark":
        rec = read()
        at = commit()
        for f in sys.argv[2:]:
            rec[f] = (at, sha(os.path.join(SRC, f)))
            print("marked %s at %s" % (f, at[:12]))
        write(rec)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
