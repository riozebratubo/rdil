#!/usr/bin/env python3
"""The guides and samples of DIL's third controls audit of 2026-12-31, three-way as carry.py
does the controls (base: DIL's HEAD; theirs: DIL's working file; ours: the file here).

    python tools/controls-dev/carry_1231c_guides.py

Run once, while DIL's changes are uncommitted.
"""
import os
import subprocess
import sys
import tempfile

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
DIL = os.path.normpath(os.path.join(ROOT, "..", "dil"))
PAIRS = [
    ("docs/dil_controls/03-checkables.md", "docs/controls/03-checkables.md"),
    ("docs/CUSTOM_CONTROLS_AND_STYLES.md", "docs/CUSTOM_CONTROLS_AND_STYLES.md"),
    ("samples/controlsgallery/gallery.dil", "samples/controlsgallery/gallery.dil"),
    ("samples/customstyleguide/ui/buttons.dil", "samples/customstyleguide/ui/buttons.dil"),
]
bad = 0
for rel, here in PAIRS:
    path = os.path.join(ROOT, here)
    if not os.path.exists(path):
        print("not here:", here)
        bad += 1
        continue
    base = subprocess.run(["git", "show", "HEAD:" + rel], cwd=DIL, capture_output=True, check=True).stdout
    theirs = open(os.path.join(DIL, rel), "rb").read()
    raw = open(path, "rb").read()
    crlf = b"\r\n" in raw
    with tempfile.TemporaryDirectory() as tmp:
        paths = []
        for tag, data in (("ours", raw), ("base", base), ("theirs", theirs)):
            paths.append(os.path.join(tmp, tag))
            open(paths[-1], "wb").write(data.replace(b"\r\n", b"\n"))
        r = subprocess.run(["git", "merge-file", "-p"] + paths, capture_output=True)
    if r.returncode != 0:
        bad += 1
        print("CONFLICT", here)
        continue
    out = r.stdout
    open(path, "wb").write(out.replace(b"\n", b"\r\n") if crlf else out)
    print("merged", here)
sys.exit(1 if bad else 0)
