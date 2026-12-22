#!/usr/bin/env python3
"""rdil's built-in shaders for Vulkan and Metal, checked in like the Direct3D bytecode
(DECISIONS.md D21): `rdilc --spirv-builtins` and `--msl-builtins` write
crates/rdil-shaders/src/spirv.rs and msl.rs from the GLSL in rdilc/src/glsl/builtin_shaders.rs.

    python tools/builtin-shaders/gen.py            # write both
    python tools/builtin-shaders/gen.py --check    # what rdilc writes now equals what is
                                                   # checked in; and, when a built dilc.exe
                                                   # is found, the SPIR-V words and the MSL
                                                   # text equal what DIL's compiler writes
"""
import glob
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.normpath(os.path.join(HERE, "..", ".."))
REPO = os.path.normpath(os.path.join(RUST, ".."))
SRC = os.path.join(RUST, "crates", "rdil-shaders", "src")
KINDS = [("--spirv-builtins", "spirv"), ("--msl-builtins", "msl")]


def rdilc(flag, path):
    r = subprocess.run(["cargo", "run", "-q", "--release", "-p", "rdilc", "--", flag, path], cwd=RUST, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit("rdilc %s failed:\n%s%s" % (flag, r.stdout, r.stderr))


def payload(text):
    """What a header holds whatever the language it is written for: every number, and
    every string literal's characters."""
    # (the strings first: a "//" inside one is the shader's own text)
    strings = "".join(re.findall(r'"((?:[^"\\]|\\.)*)"', text))
    body = re.sub(r"//[^\n]*", "", re.sub(r'"(?:[^"\\]|\\.)*"', "", text))
    numbers = [int(x, 16) if x.lower().startswith("0x") else int(x) for x in re.findall(r"\b0x[0-9A-Fa-f]+\b|\b\d+\b", body)]
    return numbers, strings


def main():
    if "--check" not in sys.argv:
        for flag, name in KINDS:
            rdilc(flag, os.path.join(SRC, name + ".rs"))
            print("wrote %s.rs (%d bytes)" % (name, os.path.getsize(os.path.join(SRC, name + ".rs"))))
        return
    bad = 0
    dilcs = sorted(glob.glob(os.path.join(REPO, "build", "*", "**", "dilc.exe"), recursive=True), key=os.path.getmtime)
    with tempfile.TemporaryDirectory() as tmp:
        for flag, name in KINDS:
            fresh = os.path.join(tmp, name + ".rs")
            rdilc(flag, fresh)
            have = open(os.path.join(SRC, name + ".rs"), encoding="utf-8").read()
            if open(fresh, encoding="utf-8").read() != have:
                bad += 1
                print("STALE: %s.rs is not what rdilc writes now" % name)
            if dilcs:
                h = os.path.join(tmp, name + ".h")
                r = subprocess.run([dilcs[-1], flag, h], capture_output=True, text=True)
                if r.returncode != 0 or not os.path.exists(h):
                    print("(DIL's dilc would not write %s: %s)" % (name, (r.stdout + r.stderr).strip()[:200]))
                    continue
                a, b = payload(have), payload(open(h, encoding="utf-8").read())
                same = a[0] == b[0] if name == "spirv" else a[1] == b[1]
                print("%s against DIL's dilc (%s): %s" % (name, os.path.relpath(dilcs[-1], REPO), "equal" if same else "DIFFERS"))
                bad += 0 if same else 1
    print("check: %d wrong" % bad)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
