"""rdilc --format against dilc --format, file by file (R15).

    python tools/tooling/format_diff.py [--from N] [--limit N] [--indent2] [paths...]

Run from the repo root. Every .dil/.req/.qry/.nav outside rdil is formatted by both
(rdilc with --native-cxx, the repo's natives being C++); the bytes and the exit codes must
agree. Files under rust/ are rdil's (Rust natives): rdilc alone formats them, and the
result must be stable (formatting it again changes nothing) and never refused.
--indent2 runs both through stdin with a .dilformat of indent 2 above a scratch path.
"""
import os
import subprocess
import sys
import tempfile

RUST = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
REPO = os.environ.get("DIL_ROOT") or os.path.join(os.path.dirname(RUST), "dil")   # DIL's checkout
DILC = os.path.join(REPO, "build", "dilc", "bin", "dilc.exe")
RDILC = os.path.join(RUST, "target", "debug", "rdilc.exe")
EXTS = (".dil", ".req", ".qry", ".nav")
SKIP = {"build", "out", "target", "node_modules", ".git", "out_auto", "trash", "third_party"}


def files(roots):
    for root in roots:
        if os.path.isfile(root):
            yield root
            continue
        for d, dirs, fs in os.walk(root):
            dirs[:] = sorted(x for x in dirs if x not in SKIP)
            for f in sorted(fs):
                if f.endswith(EXTS):
                    yield os.path.join(d, f)


def run(cmd, data=None):
    p = subprocess.run(cmd, input=data, capture_output=True)
    return p.returncode, p.stdout, p.stderr


def main():
    args = sys.argv[1:]
    start, limit, indent2 = 0, 10**9, False
    roots = []
    i = 0
    while i < len(args):
        a = args[i]
        if a == "--from":
            start = int(args[i + 1]); i += 2; continue
        if a == "--limit":
            limit = int(args[i + 1]); i += 2; continue
        if a == "--indent2":
            indent2 = True; i += 1; continue
        roots.append(a); i += 1
    if not roots:
        roots = [REPO, RUST]
    all_files = list(files(roots))[start:start + limit]
    scratch = tempfile.mkdtemp(prefix="fmtdiff")
    if indent2:
        with open(os.path.join(scratch, ".dilformat"), "w", newline="") as f:
            f.write("indent: 2\n")
    same = differ = rust_ok = rust_bad = 0
    for path in all_files:
        rel = os.path.relpath(path, REPO).replace("\\", "/")
        if os.path.abspath(path).startswith(RUST + os.sep):
            rc, out, err = run([RDILC, "--format", path])
            rc2, out2, _ = run([RDILC, "--format", "--path", path], out)
            if rc == 0 and out == out2:
                rust_ok += 1
            else:
                rust_bad += 1
                print(f"RUST {rel}: rc={rc} stable={out == out2} {err.decode(errors='replace').strip()}")
            continue
        if indent2:
            data = open(path, "rb").read()
            fake = os.path.join(scratch, os.path.basename(path))
            a = run([DILC, "--format", "--path", fake], data)
            b = run([RDILC, "--format", "--native-cxx", "--path", fake], data)
        else:
            a = run([DILC, "--format", path])
            b = run([RDILC, "--format", "--native-cxx", path])
        if a[0] == b[0] and a[1] == b[1]:
            same += 1
        else:
            differ += 1
            print(f"DIFFER {rel}: rc {a[0]} vs {b[0]}, bytes {len(a[1])} vs {len(b[1])}")
    print(f"{same} same, {differ} differ; rust/: {rust_ok} stable, {rust_bad} not")
    return 1 if differ or rust_bad else 0


if __name__ == "__main__":
    sys.exit(main())
