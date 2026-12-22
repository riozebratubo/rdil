"""Compare only the `sema` sections (--dump-sema) of a parse_diff.py report.

    python tools/rdilc-diff/sema_sections.py [out/load.txt]

While a slice of the checker is ported but the passes after it are not, the rest of the
dump (and the diagnostics) can differ for reasons outside the slice; this says whether the
slice's own results agree. Prints each file whose sema sections differ, with a unified diff.
"""
import difflib
import os
import sys

path = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "out", "load.txt")
text = open(path, encoding="utf-8").read()
blocks = text.split("\n==== ")[1:]


def sema(s):
    at = s.find("\nsema\n")
    if at < 0:
        return []
    lines = s[at + 1:].split("\n")
    # the section ends where diagnostics start (path:line:col: or "dilc: N errors")
    out = []
    for l in lines:
        if ": error: " in l or ": warning: " in l or l.startswith("dilc: ") or l.startswith("rdilc: "):
            break
        out.append(l)
    while out and not out[-1]:
        out.pop()
    return out


bad = 0
for b in blocks:
    name = b.split("\n")[0]
    body = b.split("--- dilc\n", 1)[1]
    a, r = body.split("--- rdilc\n", 1)
    sa, sr = sema(a), sema(r)
    if sa != sr:
        bad += 1
        print("====", name)
        for l in list(difflib.unified_diff(sa, sr, lineterm="", n=0))[2:40]:
            print(l[:300])
print("%d of %d differing files differ in their sema sections" % (bad, len(blocks)))
