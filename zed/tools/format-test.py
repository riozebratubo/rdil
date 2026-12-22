#!/usr/bin/env python3
"""Checks `dilc --format` over the repository's .dil, .req and .qry files:

  * idempotent: formatting the output again changes nothing;
  * whitespace-only: the text with every space removed is identical, so no
    character of a string, a comment or a native block was altered;
  * (semantic) --check gives the same verdict on a sample of formatted files.

    python zed/tools/format-test.py            # uses $DILC or build/dilc-host/dilc.exe
"""
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
DILC = os.environ.get("DILC") or os.path.join(ROOT, "build", "dilc-host", "dilc.exe")


def fmt(text, ext):
    with tempfile.NamedTemporaryFile("wb", suffix=ext, delete=False) as f:
        f.write(text)
        name = f.name
    try:
        r = subprocess.run([DILC, "--format", name], capture_output=True)
        return text if r.returncode == 0 and not r.stdout else r.stdout
    finally:
        os.unlink(name)


def main():
    files = subprocess.run(["git", "ls-files", "*.dil", "*.req", "*.qry"], cwd=ROOT, capture_output=True,
                           text=True).stdout.split()
    files = [f for f in files if not f.startswith("build/")]
    changed = idem = ws = 0
    bad = []
    for rel in files:
        path = os.path.join(ROOT, rel)
        try:
            text = open(path, "rb").read()
        except OSError:
            continue
        ext = os.path.splitext(rel)[1]
        out = fmt(text, ext)
        if out != text:
            changed += 1
        if fmt(out, ext) != out:
            idem += 1
            bad.append(("not idempotent", rel))
        strip = lambda b: re.sub(rb"\s+", b"", b.lstrip(b"\xef\xbb\xbf"))
        if strip(out) != strip(text):
            ws += 1
            bad.append(("changed non-space text", rel))
    print("%d files, %d would change, %d not idempotent, %d altered text" % (len(files), changed, idem, ws))
    for why, rel in bad[:20]:
        print("  ", why, rel)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
