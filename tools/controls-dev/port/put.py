#!/usr/bin/env python3
"""R8: writes hand-ported native bodies into controls.

    python tools/controls-dev/port/put.py tools/controls-dev/port/bodies/<name>.txt...

A bodies file holds any number of entries:

    @@ common/popup.dil :: function dil_rescrim() native {
            if !self.opened() {
                return;
            }
    @@ common/popup.dil :: Component.onDestruction: native {
            ...

The text after `::` is the header of the native block as natives.py prints it (the line
up to and including `native {`, stripped); when a file has several blocks with one header
(two `Component.onDestruction: native {`), `#2` after it means the second. Everything up
to the next `@@` is the new body, written as it is to stand in the .dil (indented as the
body of that block). The block's old body -- the C++ in its comment and the `todo!` -- is
replaced whole. An entry whose body is already there changes nothing, so a file can be
put again. Run from . The bodies files are kept: they are the record of what was
ported by hand, and what `put.py` is run with again if a control is copied from DIL anew.
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.normpath(os.path.join(HERE, "..")))
from natives import bodies  # noqa: E402

CONTROLS = os.path.normpath(os.path.join(HERE, "..", "..", "..", "controls"))


def entries(path):
    out, cur = [], None
    for line in open(path, encoding="utf-8").read().split("\n"):
        m = re.match(r"^@@ (\S+) :: (.*?)(?: #(\d+))?\s*$", line)
        if m:
            cur = [m.group(1), m.group(2).strip(), int(m.group(3) or 1), []]
            out.append(cur)
        elif cur is not None:
            cur[3].append(line)
    return out


def main():
    bad = 0
    for arg in sys.argv[1:]:
        for rel, head, nth, lines in entries(arg):
            p = os.path.join(CONTROLS, rel)
            text = open(p, encoding="utf-8").read()
            found = [b for b in bodies(text) if b[1] == head]
            if len(found) < nth:
                print("%s: no block `%s`%s" % (rel, head, " #%d" % nth if nth > 1 else ""))
                bad += 1
                continue
            _, _, old, start, end = found[nth - 1]
            while lines and not lines[-1].strip():
                lines.pop()
            while lines and not lines[0].strip():
                lines.pop(0)
            # the closing brace stands where the header's line starts
            line_start = text.rfind("\n", 0, start) + 1
            pad = re.match(r"\s*", text[line_start:start]).group(0)
            new = "\n" + "\n".join(lines) + "\n" + pad
            if old == new:
                continue
            text = text[:start] + new + text[end:]
            with open(p, "w", encoding="utf-8", newline="\n") as f:
                f.write(text)
            print("put %s :: %s" % (rel, head))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
