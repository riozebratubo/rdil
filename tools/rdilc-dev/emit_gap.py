"""What DIL compiles and rdil does not: every tracked .dil of DIL's through rdilc, and the
ones it refuses through dilc too. Runs compilers already built; builds nothing.

    python emit_gap.py <repo> <dilc.exe> <rdilc.exe> <out.txt> [--only <path prefix>] [--controls <dir>]

Groups, in the report:
  not emitted   dilc writes it, rdilc says "... is not emitted yet" (exit 3)
  refused       dilc writes it, rdilc's checker gives an error
  panic         rdilc ended any other way
A file both refuse is counted only. Both get DIL's controls (Material), every opt-in module, and
the .req, .qry and .nav files of the same project folder (or, in a test, of the same folder).
"""
import collections
import concurrent.futures
import os
import re
import subprocess
import sys
import tempfile

repo, dilc, rdilc, report = sys.argv[1:5]
only = sys.argv[sys.argv.index("--only") + 1] if "--only" in sys.argv else ""
repo, dilc, rdilc = (os.path.abspath(p) for p in (repo, dilc, rdilc))

listed = subprocess.run(["git", "-C", repo, "ls-files", "-z", "*.dil"], capture_output=True).stdout
files = [f for f in listed.decode("utf-8").split("\0") if f and not f.startswith(("rust/", "dil/controls/")) and f.startswith(only)]


asked = subprocess.run(["git", "-C", repo, "ls-files", "-z", "*.req", "*.qry", "*.nav"], capture_output=True).stdout.decode("utf-8").split("\0")
controls = sys.argv[sys.argv.index("--controls") + 1] if "--controls" in sys.argv else os.path.join(repo, "dil", "controls")
STYLE = ["--controls", controls, "--style", "Material"]
for m in ("audio", "nav", "inbound", "tray"):
    STYLE += ["--module", m]


def extra(f):
    """The project's requests, queries and routes."""
    top = "/".join(f.split("/")[:2]) if f.startswith(("apps/", "samples/", "converted/")) else os.path.dirname(f)
    flag = {".req": "--requests", ".qry": "--queries", ".nav": "--routes"}
    out = []
    for a in asked:
        if a.startswith(top + "/") and (top.count("/") == 1 or os.path.dirname(a) == top):
            out += [flag[a[-4:]], os.path.join(repo, a)]
    return out


def run(args):
    try:
        r = subprocess.run(args, capture_output=True, cwd=repo, timeout=60)
        return r.returncode, (r.stdout + r.stderr).decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return -999, "timed out"


def one(f):
    path = os.path.join(repo, f)
    more = STYLE + extra(f)
    with tempfile.TemporaryDirectory() as tmp:
        rc, said = run([rdilc, "--emit-rust", os.path.join(tmp, "o.rs"), "--hooks", "--native-cxx", path, *more])
        if rc == 0:
            return f, "both or rdilc", ""
        drc, _ = run([dilc, path, "-o", tmp, *more])
    if drc != 0:
        return f, "both refuse" if rc in (1, 3) else "panic (dilc refuses)", said
    return f, {3: "not emitted", 1: "refused"}.get(rc, "panic"), said


groups = collections.defaultdict(list)
with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
    for f, g, said in pool.map(one, files):
        groups[g].append((f, said))

with open(report, "w", encoding="utf-8") as o:
    for g in sorted(groups):
        o.write(f"## {g}: {len(groups[g])}\n")
        if g in ("both or rdilc", "both refuse"):
            continue
        why = collections.defaultdict(list)
        for f, said in groups[g]:
            lines = [l for l in said.splitlines() if "not emitted yet" in l or " error: " in l or "panicked" in l] or said.splitlines()[:1] or ["(no output)"]
            for l in dict.fromkeys(re.sub(r"^.*?(rdilc: |error: )", "", l) for l in lines[:6]):
                why[l].append(f)
        for l, fs in sorted(why.items(), key=lambda x: -len(x[1])):
            o.write(f"{len(fs):5}  {l}\n")
            for f in fs[:12]:
                o.write(f"         {f}\n")
print({g: len(v) for g, v in groups.items()})
