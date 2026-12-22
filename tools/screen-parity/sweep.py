#!/usr/bin/env python3
"""The whole verification round in one go, for a tree that several sessions write to:

  1. builds rdilc (release) and says so if it does not build;
  2. adds to screens.txt every screen under screens/ that now emits (pending.sh add);
  3. runs run.ps1; when the Rust or the C++ runner does not build because of one screen's
     generated code, takes that screen out of screens.txt (the "quarantine": printed with
     its first errors, and kept in out/quarantine.txt so it is not added back this round)
     and runs again, up to a few times;
  4. prints the differences screen by screen (by_screen.py).

    python sweep.py [count=150]

A quarantined screen comes back by itself in the next round (pending.sh add), once its
generated code compiles.
"""
import os
import re
import subprocess
import sys

from screen_names import screen_name

here = os.path.dirname(os.path.abspath(__file__))
rust = os.path.normpath(os.path.join(here, "..", ".."))
# DIL's checkout: DIL_ROOT, else the one beside rdil
dil = os.path.normpath(os.environ.get("DIL_ROOT") or os.path.join(rust, "..", "dil"))
count = sys.argv[1] if len(sys.argv) > 1 else "150"
ansi = re.compile(r"\x1b\[[0-9;]*m")


def sh(args, cwd):
    p = subprocess.run(args, cwd=cwd, capture_output=True)
    return p.returncode, ansi.sub("", (p.stdout + p.stderr).decode("utf-8", "replace")).replace("\r", "")


code, out = sh(["cargo", "build", "-p", "rdilc", "--release"], rust)
if code != 0:
    errs = [l for l in out.split("\n") if l.startswith("error") or l.strip().startswith("-->")]
    print("rdilc does not build:\n" + "\n".join(errs[:20]))
    sys.exit(1)

txt = os.path.join(here, "screens.txt")
qfile = os.path.join(here, "out", "quarantine.txt")
quarantined = {}


def drop(screen):
    lines = open(txt).read().split("\n")
    keep = [l for l in lines if not (l.endswith(".dil") and screen_name(l) == screen)]
    if len(keep) != len(lines):
        open(txt, "w", newline="\n").write("\n".join(keep))
        return True
    return False


code, out = sh(["sh", "tools/screen-parity/pending.sh", "add"], rust)
print(out.strip())
# ...and every ok_ case of DIL's own tests that rdilc now emits (survey.sh says which do
# not), but for the ones with native C++ bodies, which no Rust compiler takes
code, out = sh(["sh", "tools/rdilc-dev/survey.sh", "0"], rust)
print(out.strip().split("\n")[0])
waiting = set()
for l in open(os.path.join(rust, "target", "emit-probe", "refusals.txt"), encoding="utf-8", errors="replace"):
    waiting.add(l.split("\t")[0])
listed = open(txt).read()
import glob
added = []
for f in sorted(glob.glob(os.path.join(dil, "tests", "*", "cases", "ok_*.dil"))):
    name = os.path.basename(f)[:-4]
    rel = "tests/%s/cases/%s.dil" % (os.path.basename(os.path.dirname(os.path.dirname(f))), name)
    if name in waiting or rel in listed:
        continue
    body = open(f, encoding="utf-8", errors="replace").read()
    if re.search(r"\bnative\b", body):
        continue
    added.append(rel)
if added:
    open(txt, "a", newline="\n").write("".join("%s\n" % r for r in added))
    print("added %d of DIL's cases: %s" % (len(added), " ".join(os.path.basename(r)[:-4] for r in added)))
# A screen set aside earlier stays out until rdilc writes something else for it: its probe
# emission is hashed when it is set aside (out/quarantine.json, with its errors, which
# out/quarantine_errors.txt repeats for whoever cannot run this).
import hashlib
import json
qjson = os.path.join(here, "out", "quarantine.json")
kept = json.load(open(qjson)) if os.path.exists(qjson) else {}


def path_of(screen):
    for l in open(txt).read().split("\n"):
        if l.endswith(".dil") and screen_name(l) == screen:
            return l
    return None


def probe_hash(rel):
    # rel is a line of screens.txt: rdil/... is in this repository, any other in DIL's checkout
    f = os.path.join(rust, rel[5:]) if rel.startswith("rdil/") else os.path.join(dil, rel)
    twin = f[:-4] + ".cxx.dil"
    tmp = os.path.join(rust, "target", "emit-probe", "sweep_probe.rs")
    args = [os.path.join(rust, "target", "release", "rdilc.exe"), "--emit-rust", tmp]
    if not os.path.exists(twin):
        args.append("--native-cxx")
    subprocess.run(args + [f], capture_output=True)
    return hashlib.sha1(open(tmp, "rb").read()).hexdigest() if os.path.exists(tmp) else ""


still = {}
for screen, rec in kept.items():
    rel = rec.get("path") or path_of(screen)
    # (a C++-side failure -- dilc's output or a twin -- is not rdilc's to change: tried again each round)
    cxx = any(e.startswith(("error C", "error LNK")) for e in rec.get("errors", []))
    if rel and not cxx and probe_hash(rel) == rec.get("hash"):
        still[screen] = rec
        drop(screen)
if still:
    print("still set aside (rdilc writes the same for them): " + " ".join(sorted(still)))
kept = still
# what has no C++ twin, or the owner asked to keep out: one name a line in hold.txt
hold = os.path.join(here, "hold.txt")
if os.path.exists(hold):
    for s in open(hold).read().split():
        drop(s)

for attempt in range(6):
    code, out = sh(["pwsh", "-NoProfile", "-File", "run.ps1", "-Count", count], here)
    if "did not build" not in out:
        break
    bad = {}
    lines = out.split("\n")
    for i, l in enumerate(lines):
        m = re.search(r"--> src\\([A-Za-z0-9_]+)\.rs:(\d+)", l)
        if m and i > 0 and lines[i - 1].startswith("error"):
            bad.setdefault(m.group(1), []).append(lines[i - 1][:200] + "  (" + l.strip()[:60] + ")")
        # (a C++ twin of a screen with native bodies: its errors name out\twins\<screen>.dil)
        m = re.search(r"twins\\([A-Za-z0-9_]+)\.dil\(\d+,\d+\): (error .*)", l)
        if m:
            bad.setdefault(m.group(1), []).append(m.group(2)[:260])
        m = re.search(r"\b([A-Za-z0-9_]+)\.dil\.(?:obj|cpp).*?: (error .*)", l)
        if m:
            bad.setdefault(m.group(1), []).append(m.group(2)[:260])
    bad = {s: e for s, e in bad.items() if s not in ("paint_cache_test", "main")}
    if not bad:
        print("a runner does not build, and not because of one screen:")
        print("\n".join([l for l in lines if "error" in l][:25]))
        sys.exit(1)
    for s, e in bad.items():
        rel = path_of(s)
        if drop(s):
            quarantined[s] = e
            kept[s] = {"path": rel, "hash": probe_hash(rel) if rel else "", "errors": e[:12]}
            # the generated Rust that failed, for whoever fixes it: out/quarantine/<screen>.rs
            src = os.path.join(here, "out", "rs", "src", s + ".rs")
            if os.path.exists(src):
                os.makedirs(os.path.join(here, "out", "quarantine"), exist_ok=True)
                import shutil
                shutil.copyfile(src, os.path.join(here, "out", "quarantine", s + ".rs"))
            print("QUARANTINED %s:\n  %s" % (s, "\n  ".join(e[:8])))
        else:
            print("errors in %s, which is not a screen of screens.txt:\n  %s" % (s, "\n  ".join(e[:8])))
            sys.exit(1)

os.makedirs(os.path.dirname(qfile), exist_ok=True)
open(qfile, "w", newline="\n").write("".join("%s\n" % s for s in kept))
json.dump(kept, open(qjson, "w"), indent=1)
with open(os.path.join(here, "out", "quarantine_errors.txt"), "w", newline="\n", encoding="utf-8") as f:
    for s in sorted(kept):
        f.write("%s (%s)\n  %s\n" % (s, kept[s].get("path"), "\n  ".join(kept[s].get("errors", []))))
said = [l for l in out.split("\n") if "not emitted yet" in l and "screens," in l]
print("\n".join(said))
code, out = sh([sys.executable, "by_screen.py"], here)
print(out.strip())
