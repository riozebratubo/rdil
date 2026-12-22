#!/usr/bin/env python3
"""R8: every native body of controls that is still C++ is put inside a comment, with
`todo!("R8: not ported")` after it, so the whole library parses and type-checks as Rust
while the bodies are ported one at a time. The C++ stays where its Rust is to be written.

    python tools/controls-dev/port/stub.py        (from the repository's root)

A body is taken for C++ by what only C++ writes (`dil::`, a C cast, `nullptr`, `std::`,
`self.fn_x(c`, `static_cast`, ...). A file-level block gets the comment and no `todo!`.
What is left to port: `python tools/controls-dev/natives.py controls --todo`.
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.normpath(os.path.join(HERE, "..")))
from natives import bodies  # noqa: E402

CONTROLS = os.path.normpath(os.path.join(HERE, "..", "..", "..", "controls"))
CXX = re.compile(r"\bdil::|\(float\)|\(int\)|\(double\)|\bnullptr\b|\bstd::|static_cast|\bconst (?:float|bool|int|double|auto|dil)\b|#include|\.c_str\(\)|self\.fn_\w+\(c\b|\bauto[ *&]|->\w+\(|\bTheme::[a-z]\w*\(\)|_\.\w+ = |\(void\)|dil_overlay_parent_|\.children\.empty\(\)|\.mirrored\(\)|dil_dialog_kind\(\)")
MARK = 'todo!("R8'


def main():
    files = count = 0
    for d, _, names in sorted(os.walk(CONTROLS)):
        for n in sorted(names):
            if not n.endswith(".dil"):
                continue
            p = os.path.join(d, n)
            text = open(p, encoding="utf-8").read()
            out, at, k = [], 0, 0
            for line, head, body, start, end in bodies(text):
                if MARK in body or "R8, still C++" in body or not CXX.search(body):
                    continue
                top = head.startswith("native")
                pad = "" if top else "        "
                one_line = "\n" not in body
                kept = body.strip("\n") if not one_line else pad + body.strip()
                new = "\n%s/* R8, still C++:\n%s\n%s*/\n" % (pad, kept, pad)
                if not top:
                    new += '        todo!("R8: not ported")\n    '
                out.append(text[at:start])
                out.append(new)
                at = end
                k += 1
            if k:
                out.append(text[at:])
                with open(p, "w", encoding="utf-8", newline="\n") as f:
                    f.write("".join(out))
                files += 1
                count += k
    print("%d bodies in %d files are C++ still, now commented with a todo" % (count, files))


if __name__ == "__main__":
    main()
