#!/usr/bin/env python3
"""Checks that rdil's version is written the same everywhere, and equals DIL's (D8, D12).

    rdil_version.txt                 1.0.0.6     (the real version)
    Cargo.toml [workspace.package]   1.0.0+6     (build 0: 1.0.0)
    crates/rdil/src/lib.rs           VERSION, VERSION_STRING
    DIL's dil/dil_version.h              DIL_VERSION_STRING / _MAJOR.._BUILD ($DIL_ROOT, else ../dil)

Exit 0 when they agree, 1 with a line per disagreement. --set X.Y.Z[.B] writes the
rdil files (never DIL's) to that version first.
"""
import os
import pathlib
import re
import sys

RUST = pathlib.Path(__file__).resolve().parent.parent
DIL = pathlib.Path(os.environ.get("DIL_ROOT") or RUST.parent / "dil")   # DIL's checkout
VERSION_RE = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:\.(0|[1-9][0-9]*))?$")


def parse(text):
    m = VERSION_RE.match(text.strip())
    if not m:
        return None
    return tuple(int(g) if g is not None else 0 for g in m.groups())


def spell(v):
    return "%d.%d.%d" % v[:3] if v[3] == 0 else "%d.%d.%d.%d" % v


def cargo_spell(v):
    return "%d.%d.%d" % v[:3] if v[3] == 0 else "%d.%d.%d+%d" % v


def read_all():
    found = {}
    txt = (RUST / "rdil_version.txt").read_text(encoding="utf-8")
    found["rdil_version.txt"] = parse(txt)

    cargo = (RUST / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"', cargo, re.M | re.S)
    cv = None
    if m:
        cm = re.match(r"^(\d+)\.(\d+)\.(\d+)(?:\+(\d+))?$", m.group(1))
        if cm:
            cv = tuple(int(g) if g is not None else 0 for g in cm.groups())
    found["Cargo.toml"] = cv

    lib = (RUST / "crates/rdil/src/lib.rs").read_text(encoding="utf-8")
    m = re.search(r"VERSION: Version = Version \{ major: (\d+), minor: (\d+), patch: (\d+), build: (\d+) \}", lib)
    found["rdil::VERSION"] = tuple(int(g) for g in m.groups()) if m else None
    m = re.search(r'VERSION_STRING: &str = "([^"]+)"', lib)
    found["rdil::VERSION_STRING"] = parse(m.group(1)) if m else None
    if m and found["rdil::VERSION_STRING"] and m.group(1) != spell(found["rdil::VERSION_STRING"]):
        found["rdil::VERSION_STRING (spelling)"] = None

    h = (DIL / "dil/dil_version.h").read_text(encoding="utf-8")
    parts = [re.search(r"#define DIL_VERSION_%s (\d+)" % p, h) for p in ("MAJOR", "MINOR", "PATCH", "BUILD")]
    found["dil/dil_version.h"] = tuple(int(p.group(1)) for p in parts) if all(parts) else None
    return found


def write_all(v):
    (RUST / "rdil_version.txt").write_text(spell(v) + "\n", encoding="utf-8")
    p = RUST / "Cargo.toml"
    s = p.read_text(encoding="utf-8")
    s = re.sub(r'(^\[workspace\.package\][^\[]*?^version\s*=\s*")[^"]+(")',
               lambda m: m.group(1) + cargo_spell(v) + m.group(2), s, count=1, flags=re.M | re.S)
    p.write_text(s, encoding="utf-8")
    p = RUST / "crates/rdil/src/lib.rs"
    s = p.read_text(encoding="utf-8")
    s = re.sub(r"Version \{ major: \d+, minor: \d+, patch: \d+, build: \d+ \}",
               "Version { major: %d, minor: %d, patch: %d, build: %d }" % v, s, count=1)
    s = re.sub(r'(VERSION_STRING: &str = ")[^"]+(")', lambda m: m.group(1) + spell(v) + m.group(2), s, count=1)
    p.write_text(s, encoding="utf-8")


def main(argv):
    if len(argv) == 3 and argv[1] == "--set":
        v = parse(argv[2])
        if not v:
            print("not a version: %s" % argv[2])
            return 1
        write_all(v)
    found = read_all()
    want = found["dil/dil_version.h"]
    bad = [k for k, v in found.items() if v is None or v != want]
    if want is None:
        print("dil/dil_version.h: no version found")
        return 1
    if bad:
        for k in bad:
            print("%s: %s, DIL is %s" % (k, spell(found[k]) if found[k] else "unreadable", spell(want)))
        return 1
    print("rdil %s = DIL %s" % (spell(found["rdil_version.txt"]), spell(want)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
