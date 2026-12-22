"""rdilc --lint against dilc --lint, file by file (R15).

    python tools/tooling/lint_diff.py [--from N] [--limit N] [--rules all] [roots...]

Each .dil (default roots: samples and tests of DIL's checkout -- DIL_ROOT, else the one
beside rdil) is linted by both
with DIL's controls in the Material style and --accessibility; rdilc reads the repo's
native blocks as C++ (--native-cxx). Their messages (line endings aside) and exit codes
must agree. `--rules all` writes a .dillint turning every rule on in a scratch copy's
folder, so the off-by-default rules are compared too.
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
SKIP = {"build", "out", "target", "node_modules", ".git", "out_auto", "trash", "third_party", "controls"}


def files(roots):
    for root in roots:
        if os.path.isfile(root):
            yield root
            continue
        for d, dirs, fs in os.walk(root):
            dirs[:] = sorted(x for x in dirs if x not in SKIP)
            for f in sorted(fs):
                if f.endswith(".dil"):
                    yield os.path.join(d, f)


def lint(exe, path, extra):
    args = [exe, "--lint", path, "--controls", os.path.join(REPO, "dil", "controls"), "--style", "material",
            "--accessibility"] + extra
    p = subprocess.run(args, capture_output=True, timeout=300)
    text = (p.stdout + p.stderr).decode("utf-8", "replace").replace("\r\n", "\n")
    # each compiler's own name in its error count line
    text = text.replace("rdilc:", "dilc:")
    return p.returncode, text


def main():
    args = sys.argv[1:]
    start, limit, all_rules = 0, 10**9, False
    roots = []
    i = 0
    while i < len(args):
        if args[i] == "--from":
            start = int(args[i + 1]); i += 2; continue
        if args[i] == "--limit":
            limit = int(args[i + 1]); i += 2; continue
        if args[i] == "--rules":
            all_rules = args[i + 1] == "all"; i += 2; continue
        roots.append(args[i]); i += 1
    if not roots:
        roots = [os.path.join(REPO, r) for r in ("samples", "tests")]
    todo = list(files(roots))[start:start + limit]
    same = differ = clean = 0
    for path in todo:
        rel = os.path.relpath(path, REPO).replace("\\", "/")
        target = path
        scratch = None
        if all_rules:
            # The .dillint beside a copy: imports resolve from the copy's folder, so the
            # whole folder is copied.
            scratch = tempfile.mkdtemp(prefix="lintdiff")
            src_dir = os.path.dirname(path)
            for n in os.listdir(src_dir):
                s = os.path.join(src_dir, n)
                if os.path.isfile(s):
                    shutil.copy(s, scratch)
            with open(os.path.join(scratch, ".dillint"), "w", newline="") as f:
                f.write('{ "rules": { "unused-id": "warn", "unused-field": "warn", '
                        '"unused-enum-value": "warn", "i18n-untranslated": "warn" } }\n')
            target = os.path.join(scratch, os.path.basename(path))
        try:
            a = lint(DILC, target, [])
            b = lint(RDILC, target, ["--native-cxx"])
        except subprocess.TimeoutExpired:
            print(f"TIMEOUT {rel}")
            differ += 1
            continue
        finally:
            pass
        if scratch:
            a = (a[0], a[1].replace(target.replace("\\", "/"), "X").replace(target, "X"))
            b = (b[0], b[1].replace(target.replace("\\", "/"), "X").replace(target, "X"))
            shutil.rmtree(scratch, ignore_errors=True)
        if a == b:
            same += 1
            if "[" in a[1]:
                clean += 0
            else:
                clean += 1
        else:
            differ += 1
            print(f"DIFFER {rel}: exit {a[0]} vs {b[0]}")
            al, bl = a[1].splitlines(), b[1].splitlines()
            for x in [l for l in al if l not in bl][:4]:
                print("   dilc : " + x[:220])
            for x in [l for l in bl if l not in al][:4]:
                print("   rdilc: " + x[:220])
    print(f"{same} same ({same - clean} with findings), {differ} differ")
    return 1 if differ else 0


if __name__ == "__main__":
    sys.exit(main())
