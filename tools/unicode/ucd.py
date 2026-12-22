"""Shared helpers for rdil's Unicode table generators (DECISIONS.md D13).

Each generator reads the same Unicode Character Database version DIL's generator read,
writes a Rust table into crates/rdil-text/src/tables/, and checks that its arrays hold
exactly the numbers of DIL's generated C++ header (`check_against_dil`).

UCD files are downloaded once into tools/unicode/ucd/<version>/ (gitignored) from
https://www.unicode.org/Public/<version>/ucd/.
"""
import os
import re
import sys
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.abspath(os.path.join(HERE, "..", ".."))
REPO = os.path.abspath(os.path.join(RUST, ".."))
TABLES = os.path.join(RUST, "crates", "rdil-text", "src", "tables")

# Where a file lives under ucd/ when it is not at the top.
SUBDIR = {
    "GraphemeBreakProperty.txt": "auxiliary",
    "GraphemeBreakTest.txt": "auxiliary",
    "LineBreakTest.txt": "auxiliary",
    "WordBreakProperty.txt": "auxiliary",
    "emoji-data.txt": "emoji",
    "DerivedGeneralCategory.txt": "extracted",
    "DerivedBinaryProperties.txt": "extracted",
    "DerivedBidiClass.txt": "extracted",
    "DerivedLineBreak.txt": "extracted",
    "DerivedEastAsianWidth.txt": "extracted",
    "BidiCharacterTest.txt": "",
}


def path(version, name):
    """The local copy of `name` from UCD `version`, downloaded the first time."""
    d = os.path.join(HERE, "ucd", version)
    p = os.path.join(d, name)
    if not os.path.exists(p):
        os.makedirs(d, exist_ok=True)
        sub = SUBDIR.get(name)
        url = "https://www.unicode.org/Public/%s/ucd/%s%s" % (version, sub + "/" if sub else "", name)
        req = urllib.request.Request(url, headers={"User-Agent": "rdil-table-generator"})
        print("fetching", url, file=sys.stderr)
        with urllib.request.urlopen(req, timeout=120) as r:
            data = r.read()
        with open(p, "wb") as f:
            f.write(data)
    return p


def lines(version, name):
    """The data lines of a UCD file: comments dropped, fields split on ';' and stripped."""
    with open(path(version, name), encoding="utf-8") as f:
        for line in f:
            line = line.split("#", 1)[0].strip()
            if line:
                yield [x.strip() for x in line.split(";")]


def cp_range(s):
    if ".." in s:
        a, b = s.split("..")
        return int(a, 16), int(b, 16)
    return int(s, 16), int(s, 16)


# ---------------------------------------------------------------------------
# Writing Rust
# ---------------------------------------------------------------------------


def rust_file(name, header_lines, body_lines):
    """Writes crates/rdil-text/src/tables/<name>.rs."""
    os.makedirs(TABLES, exist_ok=True)
    out = os.path.join(TABLES, name + ".rs")
    text = "\n".join(["//! " + h if h else "//!" for h in header_lines]) + "\n\n" + "\n".join(body_lines) + "\n"
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    return out


def rows(items, per_row, fmt):
    """Array element lines, `per_row` items each, each item written by `fmt`."""
    out = []
    row = []
    for it in items:
        row.append(fmt(it))
        if len(row) == per_row:
            out.append("    " + " ".join(row))
            row = []
    if row:
        out.append("    " + " ".join(row))
    return out


# ---------------------------------------------------------------------------
# Checking against DIL
# ---------------------------------------------------------------------------

_NUM = re.compile(r"-?0[xX][0-9a-fA-F]+|-?\d+")


def dil_array(header, name):
    """Every integer in the initializer of DIL array `name` in `header` (repo-relative),
    flattened in source order."""
    with open(os.path.join(REPO, header), encoding="utf-8") as f:
        text = f.read()
    m = re.search(r"\b" + re.escape(name) + r"\s*\[[^\]]*\]\s*=\s*\{", text)
    if not m:
        raise SystemExit("%s: no array %s" % (header, name))
    depth, i = 1, m.end()
    start = i
    while depth:
        c = text[i]
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
        i += 1
    body = text[start:i - 1]
    body = re.sub(r"//[^\n]*", "", body)
    return [int(x.rstrip("uUlL"), 0) for x in _NUM.findall(re.sub(r"(0[xX][0-9a-fA-F]+|\d+)[uUlL]+", r"\1", body))]


def dil_array_text(header, name):
    """The raw initializer text of DIL array `name`."""
    with open(os.path.join(REPO, header), encoding="utf-8") as f:
        text = f.read()
    m = re.search(r"\b" + re.escape(name) + r"\s*\[[^\]]*\]\s*=\s*\{", text)
    if not m:
        raise SystemExit("%s: no array %s" % (header, name))
    depth, i = 1, m.end()
    start = i
    while depth:
        c = text[i]
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
        i += 1
    return text[start:i - 1]


def dil_strings(header, name):
    """The string literals in DIL array `name`, in source order."""
    return re.findall(r'"((?:[^"\\]|\\.)*)"', dil_array_text(header, name))


def check_strings(header, pairs):
    bad = 0
    for name, ours in pairs:
        theirs = dil_strings(header, name)
        if theirs != list(ours):
            bad += 1
            print("DIFFERS %s %s strings: DIL %d, rdil %d" % (header, name, len(theirs), len(ours)))
        else:
            print("same    %s %s (%d strings)" % (header, name, len(theirs)))
    if bad:
        sys.exit(1)


def numbers_without_strings(header, name):
    """dil_array, ignoring the digits inside string literals."""
    body = re.sub(r'"(?:[^"\\]|\\.)*"', "", dil_array_text(header, name))
    body = re.sub(r"//[^\n]*", "", body)
    body = re.sub(r"(0[xX][0-9a-fA-F]+|\d+)[uUlL]+", r"\1", body)
    return [int(x, 0) for x in _NUM.findall(body)]


def check_against_dil(header, pairs):
    """`pairs`: (DIL array name, our flattened numbers). Exits non-zero on a difference."""
    bad = 0
    for name, ours in pairs:
        theirs = dil_array(header, name)
        if theirs != list(ours):
            bad += 1
            n = next((i for i, (a, b) in enumerate(zip(theirs, ours)) if a != b), min(len(theirs), len(ours)))
            print("DIFFERS %s %s: DIL %d numbers, rdil %d; first difference at %d" % (header, name, len(theirs), len(ours), n))
        else:
            print("same    %s %s (%d numbers)" % (header, name, len(theirs)))
    if bad:
        sys.exit(1)
