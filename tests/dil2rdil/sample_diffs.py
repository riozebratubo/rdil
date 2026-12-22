"""R18's check of the hand-finished samples against dil2rdil (D79).

Each samples/<name> that came from DIL's samples/<name> keeps `dil2rdil.diff`: the
unified diff from dil2rdil's output to the hand-finished sample. This converts each sample
again (into build/dil2rdil/<name>, the place the reports name) and compares the diff
it gets now with the stored one. A change in either the converter or the sample shows up
as a mismatch, and is approved by running it again with --update.

    python tests/dil2rdil/sample_diffs.py                  # every sample with a stored diff
    python tests/dil2rdil/sample_diffs.py --only fetch,api
    python tests/dil2rdil/sample_diffs.py --update         # write the diffs as they are now
    python tests/dil2rdil/sample_diffs.py --adopt fetch    # copy a conversion into samples
                                                           # (a sample to finish by hand)

Files not compared: what a build or a check leaves (check.log, Cargo.lock, target/) and
the diff itself.
"""

import argparse
import difflib
import os
import shutil
import subprocess
import sys

RUST = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
REPO = os.environ.get("DIL_ROOT") or os.path.join(os.path.dirname(RUST), "dil")   # DIL's checkout
SKIP_FILES = {"check.log", "Cargo.lock", "dil2rdil.diff"}
SKIP_DIRS = {"target", "out", "build"}


def files_of(root):
    out = {}
    for d, dirs, fs in os.walk(root):
        dirs[:] = sorted(x for x in dirs if x not in SKIP_DIRS)
        for f in sorted(fs):
            if f in SKIP_FILES:
                continue
            p = os.path.join(d, f)
            out[os.path.relpath(p, root).replace("\\", "/")] = p
    return out


def read_lines(p):
    with open(p, "rb") as fh:
        data = fh.read()
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        return None
    return text.replace("\r\n", "\n").splitlines(keepends=True)


def tree_diff(conv, hand):
    a, b = files_of(conv), files_of(hand)
    out = []
    for rel in sorted(set(a) | set(b)):
        la = read_lines(a[rel]) if rel in a else []
        lb = read_lines(b[rel]) if rel in b else []
        if la is None or lb is None:
            # a binary file: equal or not
            da = open(a[rel], "rb").read() if rel in a else b""
            db = open(b[rel], "rb").read() if rel in b else b""
            if da != db:
                out.append(f"Binary files converted/{rel} and hand/{rel} differ\n")
            continue
        if la == lb:
            continue
        fa = f"converted/{rel}" if rel in a else "/dev/null"
        fb = f"hand/{rel}" if rel in b else "/dev/null"
        for line in difflib.unified_diff(la, lb, fa, fb, n=3):
            out.append(line if line.endswith("\n") else line + "\n\\ No newline at end of file\n")
    return "".join(out)


def convert(tool, name):
    src = os.path.join(REPO, "samples", name)
    out = os.path.join(RUST, "build", "dil2rdil", name)
    if os.path.isdir(out):
        shutil.rmtree(out)
    r = subprocess.run([tool, src, out], capture_output=True, text=True)
    if r.returncode != 0:
        raise SystemExit(f"{name}: dil2rdil failed:\n{r.stdout}{r.stderr}")
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="")
    ap.add_argument("--update", action="store_true")
    ap.add_argument("--adopt", default="")
    a = ap.parse_args()

    subprocess.run(["cargo", "build", "-q", "-p", "dil2rdil"], cwd=RUST, check=True)
    tool = os.path.join(RUST, "target", "debug", "dil2rdil.exe" if os.name == "nt" else "dil2rdil")

    if a.adopt:
        for name in [x for x in a.adopt.split(",") if x]:
            conv = convert(tool, name)
            dest = os.path.join(RUST, "samples", name)
            if os.path.exists(dest):
                raise SystemExit(f"{dest} exists: not adopted again")
            shutil.copytree(conv, dest, ignore=shutil.ignore_patterns(*SKIP_FILES, *SKIP_DIRS))
            open(os.path.join(dest, "dil2rdil.diff"), "w", encoding="utf-8", newline="\n").write("")
            print(f"{name}: adopted into samples/{name}")
        return 0

    only = {x for x in a.only.split(",") if x}
    names = sorted(
        n for n in os.listdir(os.path.join(RUST, "samples"))
        if os.path.isfile(os.path.join(RUST, "samples", n, "dil2rdil.diff"))
        and os.path.isdir(os.path.join(REPO, "samples", n))
        and (not only or n in only)
    )
    bad = 0
    for name in names:
        conv = convert(tool, name)
        hand = os.path.join(RUST, "samples", name)
        now = tree_diff(conv, hand)
        stored_p = os.path.join(hand, "dil2rdil.diff")
        stored = open(stored_p, encoding="utf-8").read().replace("\r\n", "\n")
        lines = now.count("\n")
        if a.update:
            open(stored_p, "w", encoding="utf-8", newline="\n").write(now)
            print(f"{name:<18} diff written ({lines} lines)")
        elif now == stored:
            print(f"{name:<18} ok ({lines} lines)")
        else:
            bad += 1
            p = os.path.join(RUST, "build", "dil2rdil", name + ".diff.actual")
            open(p, "w", encoding="utf-8", newline="\n").write(now)
            print(f"{name:<18} CHANGED: the diff is now {p}")
            for line in list(difflib.unified_diff(stored.splitlines(True), now.splitlines(True), "stored", "now", n=1))[:40]:
                sys.stdout.write("    " + line)
    print(f"{len(names)} samples, {bad} changed")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
