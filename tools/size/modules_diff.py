"""Two `reach.py ... modules` listings side by side: what grew and what shrank, by module.

    python tools/size/modules_diff.py <old.modules.txt> <new.modules.txt> [n]

Made in R20 (2026-12-13) to find what blank gained after the size work of 12-11
(tools/size/profiles/blank-final.modules.txt is the 12-11 listing).
"""

import re
import sys


def load(path):
    out = {}
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            m = re.match(r"\s*([\d,]+)\s+[\d.]+%\s+(.+)$", line)
            if m:
                out[m.group(2).strip()] = int(m.group(1).replace(",", ""))
    return out


def main():
    a, b = load(sys.argv[1]), load(sys.argv[2])
    n = int(sys.argv[3]) if len(sys.argv) > 3 else 25
    rows = sorted(((b.get(k, 0) - a.get(k, 0), k) for k in set(a) | set(b)), reverse=True)
    print(f"total {sum(a.values()):,} -> {sum(b.values()):,}")
    for d, k in rows[:n]:
        print(f"{d:+9,}  {a.get(k, 0):9,} -> {b.get(k, 0):9,}  {k}")
    print("...")
    for d, k in rows[-8:]:
        print(f"{d:+9,}  {a.get(k, 0):9,} -> {b.get(k, 0):9,}  {k}")


if __name__ == "__main__":
    main()
