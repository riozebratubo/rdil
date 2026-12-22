#!/usr/bin/env python3
"""R0's inventories: what rdil has to match, read from DIL's tree.

Writes (beside the plan):
  FEATURE_PARITY.md  every section of dil/README.md, every guide chapter, every opt-in
                     keyword (checked against crates/rdil/Cargo.toml's features), every
                     control and every sample
  TEST_PARITY.md     every DIL test suite with what it holds (dtest scripts, C++ tests,
                     TestCase tests written in DIL)

Run again whenever DIL changes: rows keep the rdil columns (rdil, status) a person or a
later stage filled in, matched by the row's key; rows DIL no longer has are kept at the
end under "Gone from DIL" so nothing filled in is lost silently.

    python tools/inventory/inventory.py          (writes both)
    python tools/inventory/inventory.py --check  (exit 1 if a DIL keyword has no rdil feature)
"""
import os
import pathlib
import re
import sys

RUST = pathlib.Path(__file__).resolve().parents[2]
REPO = pathlib.Path(os.environ.get("DIL_ROOT") or RUST.parent / "dil")   # DIL's checkout
DIL = REPO / "dil"


def rel(p):
    return p.relative_to(REPO).as_posix()


# --------------------------------------------------------------------------- keep columns

def read_kept(path, key_col=0, kept_cols=(-2, -1)):
    """{key: [kept values]} from an earlier run's tables (all tables in the file)."""
    kept = {}
    if not path.exists():
        return kept
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.startswith("| ") or line.startswith("|---"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 3 or cells[key_col] in ("key", "suite", "section", "keyword", "control", "sample", "chapter"):
            continue
        kept[cells[key_col]] = [cells[i] for i in kept_cols]
    return kept


def row(cells):
    return "| " + " | ".join(str(c).replace("|", "\\|") for c in cells) + " |"


# --------------------------------------------------------------------------- features

def readme_sections():
    out = []
    h2 = ""
    in_code = False
    for line in (DIL / "README.md").read_text(encoding="utf-8").splitlines():
        if line.startswith("```"):
            in_code = not in_code
            continue
        if in_code:
            continue
        if line.startswith("## "):
            h2 = line[3:].strip()
            out.append(h2)
        elif line.startswith("### "):
            out.append(h2 + " / " + line[4:].strip())
    return out


def guide_chapters():
    out = []
    docs = REPO / "docs"
    for p in sorted(docs.glob("*.md")):
        if p.name == "README.md":
            continue
        heads = [l[3:].strip() for l in p.read_text(encoding="utf-8").splitlines() if l.startswith("## ")]
        if not heads:
            out.append(rel(p))
        for h in heads:
            out.append(rel(p) + " / " + h)
    for sub in sorted(d for d in docs.iterdir() if d.is_dir() and d.name != "images"):
        for p in sorted(sub.rglob("*.md")):
            out.append(rel(p))
    return out


def dil_keywords():
    """The opt-in words dil_app() accepts: its own option list plus each split_args helper's."""
    words = set()
    cm = (DIL / "CMakeLists.txt").read_text(encoding="utf-8")
    m = re.search(r'function\(_dil_app_android\)\s*cmake_parse_arguments\(ARG "([A-Z_;]+)"', cm)
    if m:
        words.update(m.group(1).split(";"))
    words.add("SQLITE")  # a one-value keyword whose value 'system' changes what is linked
    for f in sorted((DIL / "cmake").glob("*.cmake")):
        text = f.read_text(encoding="utf-8")
        for fn in re.finditer(r"function\(dil_[a-z_]*split_args.*?endfunction", text, re.S):
            words.update(w for w in re.findall(r'"([A-Z][A-Z_0-9]{2,})"', fn.group(0)))
    words.discard("IN_LIST")
    return sorted(words)


# Keywords whose rdil form is metadata or a differently named feature (Cargo.toml's header).
KEYWORD_MAP = {
    "SQLITE": "feature sqlite_system (SQLITE system)",
    "TEXT": "features text_bidi / text_shaping / text_emoji",
    "AUDIO": "feature audio + audio_mp3 / audio_opus / ...",
    "SOURCES": "Cargo's own sources (not an opt-in)",
    "LOCALES": "feature locales + metadata locales",
    "HYPHENATION": "feature hyphenation + metadata hyphenation",
    "DYNAMIC": "feature dynamic + metadata dynamic",
    "TRANSLATIONS": "feature translations + metadata translations",
    "TARGET_SDK": "metadata target_sdk",
    "DEMANGLER": "feature panic_messages",
    "GLYPH_SMOOTHING": "features glyph_smoothing_unhinted / _gasp",
    "UNHINTED": "feature glyph_smoothing_unhinted",
    "GASP": "feature glyph_smoothing_gasp",
}


def rdil_features():
    text = (RUST / "crates/rdil/Cargo.toml").read_text(encoding="utf-8")
    sec = text.split("[features]", 1)[1] if "[features]" in text else ""
    return set(re.findall(r"^([a-z0-9_]+)\s*=", sec, re.M))


def keyword_rows():
    feats = rdil_features()
    rows, missing = [], []
    for k in dil_keywords():
        if k in KEYWORD_MAP:
            want = KEYWORD_MAP[k]
            if "not an opt-in" in want:
                rows.append((k, want, "n/a"))
                continue
            names = re.findall(r"(?<![\w(])([a-z][a-z0-9_]+)\b", want.replace("features", "").replace("feature", "")
                               .replace("metadata", ""))
            names = [n for n in names if n != "system"]
            ok = all(n in feats or "metadata " + n in want for n in names)
        else:
            want = "feature " + k.lower()
            ok = k.lower() in feats
        if not ok:
            missing.append(k)
        rows.append((k, want, "yes" if ok else "**missing**"))
    return rows, missing


def controls():
    return [rel(p) for p in sorted((DIL / "controls").rglob("*.dil"))]


def samples():
    return sorted(d.name for d in (REPO / "samples").iterdir() if d.is_dir())


# --------------------------------------------------------------------------- tests

CPP_TEST = re.compile(r"^\s*DIL_TEST(?:_F|_ROWS)?\(", re.M)
DIL_TEST = re.compile(r"^\s*function test_\w+", re.M)


def count_suite(d):
    dtests = cpp = diltests = scripts = tst = cases = 0
    for p in d.rglob("*"):
        if not p.is_file() or "build" in p.relative_to(d).parts:
            continue
        n = p.name
        if n.endswith("-dtest.ps1"):
            dtests += 1
        elif p.suffix in (".ps1", ".sh"):
            scripts += 1
        if n.startswith("tst_") and p.suffix == ".cpp":
            tst += 1
        if any(part.endswith("cases") for part in p.relative_to(d).parts[:-1]):
            cases += 1
        if p.suffix in (".cpp", ".h"):
            cpp += len(CPP_TEST.findall(p.read_text(encoding="utf-8", errors="replace")))
        elif p.suffix == ".dil":
            diltests += len(DIL_TEST.findall(p.read_text(encoding="utf-8", errors="replace")))
    return dtests, cpp, diltests, scripts, tst, cases


def suites():
    out = []  # (key, kind)
    for d in sorted((REPO / "tests").iterdir()):
        if d.is_dir():
            kind = "support" if d.name in ("harness", "chats") else "suite"
            out.append((d, kind))
    for d in sorted([DIL / "test"] + [p for p in DIL.glob("*/test") if p.is_dir()]):
        out.append((d, "dil"))
    for base in ("apps", "converted", "samples"):
        for d in sorted((REPO / base).glob("*/tests")):
            out.append((d, base))
    platform = [
        "tools/windows/windows-suite.ps1", "tools/windows/hlsl-cases", "tools/linux/net-tests",
        "tools/linux/spirv-cases", "tools/linux/dilc-tests.sh", "tools/macos/msl-cases",
        "tools/macos/ax-smoke", "zed/tests",
    ]
    for p in platform:
        out.append((REPO / p, "platform"))
    return out


# --------------------------------------------------------------------------- write

def write_features():
    path = RUST / "FEATURE_PARITY.md"
    kept = read_kept(path)
    seen = set()
    lines = [
        "# rdil: feature parity with DIL",
        "",
        "Generated by `tools/inventory/inventory.py` from DIL's tree; run it again when DIL changes.",
        "The last two columns are kept across runs: **rdil** names where rdil has it (crate, test),",
        "**status** is `todo`, `partial`, `done` (ticked by a test, the plan \"What done means\").",
        "",
    ]

    def table(title, head, items):
        lines.extend(["## " + title, "", row(head), "|" + "---|" * len(head)])
        for cells in items:
            key = cells[0]
            seen.add(key)
            k = kept.get(key, ["", "todo"])
            lines.append(row(list(cells) + k))
        lines.append("")

    table("dil/README.md sections", ["section", "rdil", "status"], [(s,) for s in readme_sections()])
    table("Guides (docs/)", ["chapter", "rdil", "status"], [(c,) for c in guide_chapters()])
    krows, missing = keyword_rows()
    table("Opt-in keywords", ["keyword", "rdil form", "in crates/rdil/Cargo.toml", "rdil", "status"], krows)
    table("Controls (dil/controls)", ["control", "rdil", "status"], [(c,) for c in controls()])
    table("Samples", ["sample", "rdil", "status"], [(s,) for s in samples()])
    gone = [k for k in kept if k not in seen]
    if gone:
        lines.extend(["## Gone from DIL", "", row(["key", "rdil", "status"]), "|---|---|---|"])
        lines += [row([k] + kept[k]) for k in gone]
        lines.append("")
    path.write_text("\n".join(lines), encoding="utf-8")
    return missing


def write_tests():
    path = RUST / "TEST_PARITY.md"
    kept = read_kept(path)
    lines = [
        "# rdil: test parity with DIL",
        "",
        "Generated by `tools/inventory/inventory.py`; run it again when DIL changes. Every DIL suite and",
        "what it holds: `dtest` = `*-dtest.ps1` scripts, `C++` = `DIL_TEST`/`_F`/`_ROWS` cases, `DIL` =",
        "`function test_*` in TestCase files, `scripts` = other .ps1/.sh (test scripts and their helpers),",
        "`tst` = `tst_*.cpp` files (dil/test/compat), `cases` = files in `*cases` folders. The last two columns are kept across runs: **rdil** is the",
        "rdil suite that covers it, **status** `todo`, `partial`, `done`, or `n/a (reason)`.",
        "",
        row(["suite", "kind", "dtest", "C++", "DIL", "scripts", "tst", "cases", "rdil", "status"]),
        "|---|---|---|---|---|---|---|---|---|---|",
    ]
    total = [0] * 6
    seen = set()
    for d, kind in suites():
        key = rel(d)
        seen.add(key)
        if d.is_dir():
            c = count_suite(d)
        else:
            c = (0, 0, 0, 1, 0, 0)
        total = [a + b for a, b in zip(total, c)]
        k = kept.get(key, ["", "todo"])
        lines.append(row([key, kind, *c] + k))
    lines.append(row(["**total**", "", *total, "", ""]))
    gone = [k for k in kept if k not in seen and k != "**total**"]
    if gone:
        lines += ["", "## Gone from DIL", "", row(["suite", "rdil", "status"]), "|---|---|---|"]
        lines += [row([k] + kept[k]) for k in gone]
    lines.append("")
    path.write_text("\n".join(lines), encoding="utf-8")
    return total


def main(argv):
    missing = write_features()
    total = write_tests()
    print("FEATURE_PARITY.md, TEST_PARITY.md written; DIL tests: %d dtest scripts, %d C++ cases, %d DIL cases, "
          "%d other scripts, %d tst_ files, %d case files" % tuple(total))
    if missing:
        print("DIL keywords with no rdil feature: " + ", ".join(missing))
        if "--check" in argv:
            return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
