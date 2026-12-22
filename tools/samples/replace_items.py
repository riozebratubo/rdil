"""Replaces items of a dil2rdil-converted module by hand-written ones (R18's finishing).

    python tools/samples/replace_items.py <file.rs> <replacements.rs>

<replacements.rs> holds blocks that each start with a line `//@ <C++ name>` (as the
converted file's `/// C++: `<name>` (dil2rdil)` doc names it), followed by the Rust that
replaces that item: from its doc line up to the next `/// C++:` (or `// C++: the global`)
line. A block whose name is not found is appended at the end.
"""
import re
import sys

src_path, rep_path = sys.argv[1], sys.argv[2]
src = open(src_path, encoding="utf-8").read()
blocks = re.split(r"^//@ ", open(rep_path, encoding="utf-8").read(), flags=re.M)[1:]
for b in blocks:
    name, body = b.split("\n", 1)
    name = name.strip()
    marker = f"/// C++: `{name}` (dil2rdil)"
    i = src.find(marker)
    if i < 0:
        src = src.rstrip("\n") + "\n\n" + body.strip("\n") + "\n"
        print(f"appended {name}")
        continue
    m = re.compile(r"^(/// C\+\+: `|// C\+\+: the global|// dil2rdil:)", re.M).search(src, i + len(marker))
    j = m.start() if m else len(src)
    src = src[:i] + body.strip("\n") + "\n\n" + src[j:]
    print(f"replaced {name}")
open(src_path, "w", encoding="utf-8", newline="\n").write(src)
