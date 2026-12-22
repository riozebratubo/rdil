#!/usr/bin/env python3
"""D36, done once on 2026-12-08: the painting chain of rdil-ui takes the context and the
dispatcher (`Tree::render(cx, id, c, dl, d)`), as arranging does since D35, so a Canvas's
onPaint runs at the moment DIL runs it. Uses arrange_takes_cx.py's converter; kept for the
record of what was done.

    python paint_takes_cx.py
"""
import io
import os
import re

here = os.path.dirname(os.path.abspath(__file__))
src = os.path.join(here, "..", "..", "crates", "rdil-ui", "src")
code = io.open(os.path.join(here, "arrange_takes_cx.py"), encoding="utf-8").read()
ns = {"__file__": os.path.join(here, "arrange_takes_cx.py")}
exec(code[:code.index("for fname, names in FUNCS.items():")], ns)

FUNCS = {
    "paint.rs": ["render", "paint", "paint_kind", "paint_panel_and", "paint_kids", "paint_children", "paint_plain", "paint_through_cache"],
    "flick.rs": ["flick_paint"],
    "scrollbar.rs": ["bar_paint"],
    "image.rs": ["image_paint"],
    "canvas.rs": ["canvas_paint"],
}
ns["ALL"][:] = [f for fs in FUNCS.values() for f in fs]
ns["CALL"] = re.compile(r"\bself\.(%s)\(" % "|".join(ns["ALL"]))

for fname, names in FUNCS.items():
    p = os.path.join(src, fname)
    text = ns["convert"](io.open(p, encoding="utf-8").read(), names)
    io.open(p, "w", encoding="utf-8", newline="\n").write(text)
    print("converted", fname, names)
