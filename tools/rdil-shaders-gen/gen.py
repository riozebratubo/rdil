#!/usr/bin/env python3
"""Writes crates/rdil-shaders/src/variant_glsl.rs from DIL's dil/render/dil_variant_glsl.h.

The shader variants' fragment bodies are one copy in DIL, shared by dilc and the
GL backend; rdil keeps its own copy in the rdil-shaders crate (DECISIONS.md D15), made from
DIL's by this script so the two stay equal. Each `constexpr const char kName[] = "...";`
becomes `pub const NAME: &str = concat!(...);` with the comment above it kept.

    python tools/rdil-shaders-gen/gen.py [--check]

--check: exit 1 when the crate's file is not what the header makes (nothing written).
"""
import os
import re
import sys

RDIL = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
# DIL's checkout: DIL_ROOT, else the one beside rdil
REPO = os.path.abspath(os.environ.get("DIL_ROOT") or os.path.join(RDIL, "..", "dil"))
SRC = os.path.join(REPO, "dil", "render", "dil_variant_glsl.h")
DST = os.path.join(RDIL, "crates", "rdil-shaders", "src", "variant_glsl.rs")


def snake(name):
    """kBlendShader -> BLEND_SHADER"""
    return re.sub(r"(?<!^)([A-Z])", r"_\1", name[1:]).upper()


def main():
    lines = open(SRC, encoding="utf-8").read().splitlines()
    out = [
        "//! The shader variants' fragment bodies, in GLSL: DIL's",
        "//! dil/render/dil_variant_glsl.h, written out by tools/rdil-shaders-gen/gen.py.",
        "//! Do not edit: change DIL's header and run the script.",
        "//!",
        "//! A body sees uTex, vUV, vCol, fColor and its parameters uP0..uP3 (four vec4s, 64",
        "//! bytes), and is in the GLSL subset rdilc's front end accepts: no arrays, no early",
        "//! return from main().",
        "",
    ]
    comment = []
    i = 0
    count = 0
    while i < len(lines):
        ln = lines[i]
        m = re.match(r"\s*constexpr const char (k\w+)\[\] =\s*$", ln)
        if ln.strip().startswith("//"):
            comment.append(ln.strip())
            i += 1
            continue
        if not m:
            comment = []
            i += 1
            continue
        pieces = []
        i += 1
        while True:
            s = lines[i].strip()
            end = s.endswith(";")
            lit = s[:-1].strip() if end else s
            if lit:
                assert lit.startswith('"') and lit.endswith('"'), lit
                pieces.append(lit)
            i += 1
            if end:
                break
        out += [c.replace("//", "///", 1) for c in comment]
        out.append(f"pub const {snake(m.group(1))}: &str = concat!(")
        out += [f"    {p}," for p in pieces]
        out.append(");")
        out.append("")
        comment = []
        count += 1
    text = "\n".join(out).rstrip("\n") + "\n"
    if "--check" in sys.argv[1:]:
        same = os.path.exists(DST) and open(DST, encoding="utf-8").read() == text
        print("variant_glsl.rs is up to date" if same else "variant_glsl.rs differs from DIL's header")
        return 0 if same else 1
    os.makedirs(os.path.dirname(DST), exist_ok=True)
    with open(DST, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"wrote {count} bodies to {os.path.relpath(DST, RDIL)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
