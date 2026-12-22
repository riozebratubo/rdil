"""Remove stand-ins from rdilc's sema/pending.rs once their functions are ported.

    python tools/rdilc-port/unstub.py <name> [<name>...]

Each name is a `pub fn <name>(` in pending.rs: the function goes, with the `///` lines just
above it. Says which names were not there.
"""
import os
import re
import sys

PATH = os.path.join(os.path.dirname(__file__), "..", "..", "rdilc", "src", "sema", "pending.rs")

text = open(PATH, encoding="utf-8").read()
for name in sys.argv[1:]:
    # an optional doc block, then the fn up to the line that closes it at the same indent
    pat = re.compile(r"((?:[ \t]*///[^\n]*\n)*)([ \t]*)pub fn " + re.escape(name) + r"\b.*?\n\2\}\n", re.S)
    text, n = pat.subn("", text, count=1)
    if n == 0:
        print("not found:", name)
open(PATH, "w", encoding="utf-8", newline="\n").write(text)
