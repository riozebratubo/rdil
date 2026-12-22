"""The blocks adapt.py marked in a doc: list them, or put their rdil versions in.

    python tools/docs/blocks.py list <doc.md> [first] [last]   # each marked block, numbered, with
                                                               # the line before it for context
    python tools/docs/blocks.py put <doc.md> <replacements>    # apply

A replacements file holds sections that start with a line `=== N ===` (N as `list` numbers
them); what follows, up to the next section, replaces block N -- its marker and its fenced
block -- whole. A section may hold prose as well as fences, or be empty to drop the block.
Unnamed blocks stay marked. Numbers are those of the doc before the call, so one `put` can
hold every replacement of a doc.
"""

import re
import sys

MARK = "<!-- rdil-port:"


def blocks(lines):
    """(start, end) line ranges (end exclusive): the marker line through the closing fence."""
    out = []
    i = 0
    while i < len(lines):
        if lines[i].startswith(MARK):
            j = i + 1
            m = re.match(r"^(\s*)(```+|~~~+)", lines[j]) if j < len(lines) else None
            if not m:
                out.append((i, i + 1))
                i += 1
                continue
            fence = m.group(2)
            k = j + 1
            while k < len(lines) and not lines[k].lstrip().startswith(fence):
                k += 1
            out.append((i, k + 1))
            i = k + 1
        else:
            i += 1
    return out


def main():
    cmd, path = sys.argv[1], sys.argv[2]
    lines = open(path, encoding="utf-8").read().split("\n")
    bs = blocks(lines)
    if cmd == "list":
        first = int(sys.argv[3]) if len(sys.argv) > 3 else 1
        last = int(sys.argv[4]) if len(sys.argv) > 4 else len(bs)
        for n, (a, b) in enumerate(bs, 1):
            if n < first or n > last:
                continue
            ctx = next((lines[x] for x in range(a - 1, max(a - 6, -1), -1) if lines[x].strip()), "")
            print(f"=== {n} === (line {a + 1}) {ctx[:150]}")
            print("\n".join(lines[a + 1:b]))
        return
    if cmd == "put":
        text = open(sys.argv[3], encoding="utf-8").read()
        reps = {}
        for m in re.finditer(r"^=== (\d+) ===\n(.*?)(?=^=== \d+ ===\n|\Z)", text, re.S | re.M):
            reps[int(m.group(1))] = m.group(2).rstrip("\n")
        for n in sorted(reps, reverse=True):
            a, b = bs[n - 1]
            new = reps[n].split("\n") if reps[n] else []
            lines[a:b] = new
        open(path, "w", encoding="utf-8", newline="\n").write("\n".join(lines))
        print(f"{path}: {len(reps)} blocks put, {len(bs) - len(reps)} still marked")


if __name__ == "__main__":
    main()
