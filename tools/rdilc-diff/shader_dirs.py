#!/usr/bin/env python3
"""dilc vs rdilc, the shader dump directories.

For each .dil file named (or found under the directories named), runs both compilers'
`--dump-load` with `--spirv <dir> --msl <dir> --hlsl-dump <dir>` into a directory of
their own, then compares the two directories file by file (names and bytes).

    python tools/rdilc-diff/shader_dirs.py [paths...]

Paths are from DIL's checkout (DIL_ROOT, else the one beside rdil), where both run; dilc at its
build/dilc/bin/dilc.exe, rdilc at rdil's target/debug.
"""
import os
import shutil
import subprocess
import sys
import tempfile

RDIL = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
# DIL's checkout: DIL_ROOT, else the one beside rdil
REPO = os.path.abspath(os.environ.get("DIL_ROOT") or os.path.join(RDIL, "..", "dil"))
DILC = os.path.join(REPO, "build", "dilc", "bin", "dilc.exe")
RDILC = os.path.join(RDIL, "target", "debug", "rdilc.exe")


def files_of(paths):
    for p in paths:
        if os.path.isdir(p):
            for root, _, names in os.walk(p):
                for n in sorted(names):
                    if n.endswith(".dil"):
                        yield os.path.relpath(os.path.join(root, n), REPO).replace("\\", "/")
        else:
            yield p.replace("\\", "/")


def run(cmd, out):
    os.makedirs(out, exist_ok=True)
    args = ["--controls", "dil/controls", "--style", "material", "--dump-sema",
            "--spirv", out + "/spirv", "--msl", out + "/msl", "--hlsl-dump", out + "/hlsl"]
    subprocess.run(cmd + args, cwd=REPO, capture_output=True)
    got = {}
    for root, _, names in os.walk(out):
        for n in names:
            full = os.path.join(root, n)
            with open(full, "rb") as f:
                got[os.path.relpath(full, out).replace("\\", "/")] = f.read()
    return got


def main():
    paths = sys.argv[1:] or ["tools/linux/spirv-cases"]
    tmp = tempfile.mkdtemp(prefix="shader_dirs")
    same = differ = written = 0
    try:
        for i, rel in enumerate(files_of(paths)):
            a = run([DILC, rel], f"{tmp}/a{i}")
            b = run([RDILC, "--native-cxx", rel], f"{tmp}/b{i}")
            written += len(a)
            if a == b:
                same += 1
                continue
            differ += 1
            print(f"{rel}: differ")
            for n in sorted(set(a) | set(b)):
                if a.get(n) != b.get(n):
                    print(f"    {n}: dilc {len(a.get(n, b''))} bytes, rdilc {len(b.get(n, b''))} bytes"
                          + ("" if n in a and n in b else " (only one wrote it)"))
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    print(f"shader dirs: {same + differ} files, {same} agree, {differ} differ ({written} shader files written by dilc)")
    return 1 if differ else 0


if __name__ == "__main__":
    sys.exit(main())
