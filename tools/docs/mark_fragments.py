"""Marks the ```dil (and ```qry, ```req) blocks of a doc that do not compile alone as
`fragment`.

    python tools/docs/mark_fragments.py docs/STATE_AND_DATA_FLOW.md [--dry]

For the guides DIL checks through case files of their own (tools/docs-guides/<guide>/cases
in the DIL tree), whose blocks are excerpts of a sample: an excerpt names elements, ids and
globals from the rest of the sample. Runs tests/guide-docs/doc_examples.py --no-build on the
doc, and adds ` fragment` to each fence it reports failing. Read what it marked: a block that
fails for a real mistake is to be fixed, not marked.
"""

import os
import re
import subprocess
import sys

RUST = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def main():
    doc = sys.argv[1]
    dry = "--dry" in sys.argv
    r = subprocess.run([sys.executable, os.path.join(RUST, "tests", "guide-docs", "doc_examples.py"), "--no-build", doc], capture_output=True, text=True, cwd=RUST)
    said = r.stdout.split("\n")
    lines = sorted({int(m.group(1)) for m in (re.match(r"^FAIL [^:]+:(\d+)(?: \((?:qry|req)\))?$", l.strip()) for l in said) if m})
    path = os.path.join(RUST, doc) if not os.path.isabs(doc) else doc
    text = open(path, encoding="utf-8").read().split("\n")
    marked = []
    for n in lines:
        line = text[n - 1]
        if re.match(r"^\s*```(dil|qry|req)\s*$", line):
            marked.append((n, said[said.index(next(l for l in said if re.match(rf"^FAIL [^:]+:{n}(?: \(|$)", l.strip()))) + 1].strip()[:160]))
            text[n - 1] = line.rstrip() + " fragment"
    for n, why in marked:
        print(f"{n}: {why}")
    if not dry:
        open(path, "w", encoding="utf-8", newline="\n").write("\n".join(text))
    print(f"{doc}: {len(marked)} marked{' (dry)' if dry else ''}, {len(lines) - len(marked)} failing blocks left as they were")


if __name__ == "__main__":
    main()
