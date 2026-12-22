"""Which of a DIL suite's C++ cases (DIL_TEST / DIL_TEST_F / DIL_TEST_ROWS) and TestCase
functions an rdil suite has, by name: DIL's `DIL_TEST(Suite, case)` against rdil's
`rdil_test!(Suite, case, ...)`, a `.test.dil` function `test_x` against the same function
in a .test.dil under the rdil folders, and a Rust `#[test] fn case` as a last resort.

    python tools/inventory/case_audit.py from-dil/tests/controls-core tests/controls
    python tools/inventory/case_audit.py ../dil/tests/regress tests/controls tests --by-folder
    python tools/inventory/case_audit.py ../dil/tests/regress tests --missing

Paths are from . Prints, per DIL file (or per DIL sub-folder with --by-folder), how
many of its cases rdil has; --missing lists the ones it has not. Written for R18's
TEST_PARITY.md audit (D81); a name match is a strong hint, not proof that the ported case
checks the same thing.
"""

import os
import re
import sys

DIL_CASE = re.compile(r"\bDIL_TEST(?:_F|_ROWS)?\s*\(\s*(\w+)\s*,\s*(\w+)")
RDIL_CASE = re.compile(r"\brdil_test(?:_rows)?!\s*\(\s*(\w+)\s*,\s*(\w+)")
DIL_FN = re.compile(r"^\s*function\s+(test_\w+)\s*\(", re.M)
RUST_TEST = re.compile(r"#\[test\]\s*(?:#\[[^\]]*\]\s*)*fn\s+(\w+)")


def norm(name):
    """A case's name with case and underscores left out: DIL wrote some in camelCase
    (earlierWrittenPageSlides), rdil in snake_case (earlier_written_page_slides)."""
    return name.replace("_", "").lower()


def walk(root, exts):
    for d, _, files in os.walk(root):
        if any(part in ("target", "build", ".git") for part in d.replace("\\", "/").split("/")):
            continue
        for f in files:
            if f.endswith(exts):
                yield os.path.join(d, f)


def read(p):
    try:
        with open(p, encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return ""


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    by_folder = "--by-folder" in sys.argv
    missing = "--missing" in sys.argv
    if len(args) < 2:
        print(__doc__)
        return 2
    dil_root, rdil_roots = args[0], args[1:]

    have_pairs, have_names, have_fns = set(), set(), set()
    for r in rdil_roots:
        for p in walk(r, (".rs",)):
            t = read(p)
            for s, c in RDIL_CASE.findall(t):
                have_pairs.add((norm(s), norm(c)))
                have_names.add(norm(c))
            for c in RUST_TEST.findall(t):
                have_names.add(norm(c))
        for p in walk(r, (".dil",)):
            have_fns.update(norm(f) for f in DIL_FN.findall(read(p)))

    groups = {}
    for p in walk(dil_root, (".cpp", ".dil")):
        rel = os.path.relpath(p, dil_root).replace("\\", "/")
        key = rel.split("/")[0] if by_folder else rel
        t = read(p)
        cases = []
        if p.endswith(".cpp"):
            cases = [("cpp", s, c) for s, c in DIL_CASE.findall(t)]
        elif p.endswith(".test.dil") or "TestCase" in t:
            cases = [("dil", "", f) for f in DIL_FN.findall(t)]
        if not cases:
            continue
        g = groups.setdefault(key, [0, 0, []])
        for kind, s, c in cases:
            g[0] += 1
            ok = (norm(s), norm(c)) in have_pairs or norm(c) in have_names if kind == "cpp" else norm(c) in have_fns
            if ok:
                g[1] += 1
            else:
                g[2].append(f"{s}::{c}" if s else c)

    total = sum(g[0] for g in groups.values())
    found = sum(g[1] for g in groups.values())
    for key in sorted(groups):
        n, k, miss = groups[key]
        print(f"{k:4}/{n:<4} {key}")
        if missing:
            for m in miss:
                print(f"           - {m}")
    print(f"{found}/{total} cases found in rdil ({len(groups)} {'folders' if by_folder else 'files'})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
