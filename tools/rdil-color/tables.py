#!/usr/bin/env python3
"""R8 (D63): writes the constant tables of Material Color Utilities' HCT solver
(dil/third_party/mcu/cam/hct_solver.cc) as Rust, so rdil-color's copy of them is the
library's to the last digit rather than typed out by hand.

    python tools/rdil-color/tables.py        (from the repository's root; writes crates/rdil-color/src/tables.rs)
"""
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.normpath(os.path.join(HERE, "..", ".."))
SRC = os.path.join(RUST, "..", "dil", "third_party", "mcu", "cam", "hct_solver.cc")
OUT = os.path.join(RUST, "crates", "rdil-color", "src", "tables.rs")


def numbers(text, name):
    m = re.search(r"constexpr double %s\[[^\]]*\](?:\[[^\]]*\])?\s*=\s*\{(.*?)\};" % name, text, re.S)
    if not m:
        raise SystemExit("no table %s" % name)
    body = re.sub(r"//[^\n]*", "", m.group(1))
    return re.findall(r"-?\d+\.\d+(?:e-?\d+)?", body)


def main():
    text = open(SRC, encoding="utf-8").read()
    out = ["//! Material Color Utilities' HCT solver tables (cam/hct_solver.cc), written by",
           "//! tools/rdil-color/tables.py: do not edit by hand.", ""]
    for name, rust, rows in (("kScaledDiscountFromLinrgb", "SCALED_DISCOUNT_FROM_LINRGB", 3),
                             ("kLinrgbFromScaledDiscount", "LINRGB_FROM_SCALED_DISCOUNT", 3)):
        v = numbers(text, name)
        assert len(v) == 9, (name, len(v))
        out.append("pub(crate) const %s: [[f64; 3]; 3] = [" % rust)
        for r in range(rows):
            out.append("    [%s]," % ", ".join(v[r * 3:r * 3 + 3]))
        out.append("];")
        out.append("")
    v = numbers(text, "kYFromLinrgb")
    assert len(v) == 3
    out.append("pub(crate) const Y_FROM_LINRGB: [f64; 3] = [%s];" % ", ".join(v))
    out.append("")
    v = numbers(text, "kCriticalPlanes")
    assert len(v) == 255, len(v)
    out.append("pub(crate) const CRITICAL_PLANES: [f64; 255] = [")
    for i in range(0, 255, 4):
        out.append("    %s," % ", ".join(v[i:i + 4]))
    out.append("];")
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(out) + "\n")
    print("wrote", OUT)


if __name__ == "__main__":
    main()
