#!/usr/bin/env python3
"""The by-hand part of carrying DIL's second controls audit of 2026-12-31 (after carry.py,
which merged every control clean).

  - the accessibility tree says a value that is the name once;
  - the Windows host reads a ComboBox's value from its description when it has one;
  - the regression test and its screen;
  - the guides (three-way, as carry.py does the controls).

    python tools/controls-dev/carry_1231b.py

Run once.
"""
import os
import subprocess
import sys
import tempfile

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
DIL = os.path.normpath(os.path.join(ROOT, "..", "dil"))
bad = 0


def read(path):
    raw = open(os.path.join(ROOT, path), "rb").read()
    return raw.decode("utf-8").replace("\r\n", "\n"), b"\r\n" in raw


def write(path, text, crlf):
    open(os.path.join(ROOT, path), "wb").write((text.replace("\n", "\r\n") if crlf else text).encode("utf-8"))


def sub(path, old, new):
    global bad
    text, crlf = read(path)
    if text.count(old) != 1:
        bad += 1
        print("MISS (%d)" % text.count(old), path, old[:60].replace("\n", "|"))
        return
    write(path, text.replace(old, new), crlf)


sub("crates/rdil-ui/src/a11y.rs", "            description: a.description.clone(),\n",
    "            // Said once: a box with no label is called by its value, which is its\n"
    "            // description too (ComboBox).\n"
    "            description: if a.description == a.name { String::new() } else { a.description.clone() },\n")

sub("crates/rdil-host-windows/src/uia.rs",
    "                let value = if combo { n.name.clone() } else { n.description.clone() };\n"
    "                // what UIA names it: the name, or the description -- except where the\n"
    "                // description (a combo box's name) is the value\n"
    "                let name = if combo {\n"
    "                    n.description.clone()\n",
    "                // a combo box with no label is called by its value: the name is the value\n"
    "                let unlabelled = combo && n.description.is_empty();\n"
    "                let value = if unlabelled { n.name.clone() } else { n.description.clone() };\n"
    "                // what UIA names it: the name, or the description -- except where either\n"
    "                // is the value\n"
    "                let name = if unlabelled {\n"
    "                    String::new()\n")

# ---- the test -------------------------------------------------------------------------
screen = open(os.path.join(DIL, "tests", "regress", "controls-1231b", "fix-probe.dil"), "rb").read().decode("utf-8")
write("tests/controls/screens/fix-1231b-probe.dil",
      screen.replace("\r\n", "\n").replace("(fix_probe_dtest.cpp)", "(fix_1231b_test.rs)").replace("Fix1231bProbe", "Fix1231b"), False)
sub("tests/controls/build.rs", '"screens/fix-1231-probe.dil", ', '"screens/fix-1231-probe.dil", "screens/fix-1231b-probe.dil", ')
sub("tests/controls/Cargo.toml", '[[test]]\nname = "fix_1231_test"\n',
    '[[test]]\nname = "fix_1231b_test"\npath = "fix_1231b_test.rs"\nharness = false\n\n[[test]]\nname = "fix_1231_test"\n')

# ---- the guides -------------------------------------------------------------------------
GUIDES = [("docs/dil_controls/" + n, "docs/controls/" + n)
          for n in ("05-sliders-and-pickers.md", "06-indicators.md", "09-popups-dialogs-menus.md")]
for rel, here in GUIDES:
    base = subprocess.run(["git", "show", "HEAD:" + rel], cwd=DIL, capture_output=True, check=True).stdout
    theirs = open(os.path.join(DIL, rel), "rb").read()
    ours, crlf = read(here)
    with tempfile.TemporaryDirectory() as tmp:
        paths = []
        for tag, data in (("ours", ours.encode("utf-8")), ("base", base), ("theirs", theirs)):
            paths.append(os.path.join(tmp, tag))
            open(paths[-1], "wb").write(data.replace(b"\r\n", b"\n"))
        r = subprocess.run(["git", "merge-file", "-p"] + paths, capture_output=True)
    if r.returncode != 0:
        bad += 1
        print("CONFLICT", here)
        continue
    write(here, r.stdout.decode("utf-8"), crlf)

sys.exit(1 if bad else 0)
