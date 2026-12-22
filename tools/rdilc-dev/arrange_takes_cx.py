#!/usr/bin/env python3
"""D35, done once on 2026-12-08: the arrange half of rdil-ui's layout takes the context and
the dispatcher (`Tree::arrange_to(cx, id, c, rect, d)`) where it was a method of the Tree,
so a view can make its rows -- which calls the screen -- at the moment DIL does.

Each function named below goes from `fn f(&mut self, ...)` to `fn f(cx: &mut Cx, ..., d:
Dispatch<'_>)`; in its body `self.` becomes `cx.tree.`, and a call to another of them
becomes `Tree::g(cx, ..., &mut *d)`. Kept for the record of what was done, and as a
pattern should the measure half ever need the same.

    python arrange_takes_cx.py          (from anywhere; rewrites crates/rdil-ui/src)
"""
import io
import os
import re

here = os.path.dirname(os.path.abspath(__file__))
src = os.path.join(here, "..", "..", "crates", "rdil-ui", "src")

FUNCS = {
    "item.rs": ["arrange", "arrange_to", "arrange_whole", "layout_root"],
    "container.rs": ["place_anchored", "container_arrange"],
    "layouts.rs": ["box_arrange", "grid_layout_arrange", "line_arrange", "flow_arrange", "grid_arrange", "stack_arrange"],
    "flick.rs": ["flick_arrange"],
    "scrollbar.rs": ["bar_arrange_parts", "bar_arrange"],
}
ALL = [f for fs in FUNCS.values() for f in fs]
CALL = re.compile(r"\bself\.(%s)\(" % "|".join(ALL))


def body_end(s, open_brace):
    depth, i = 0, open_brace
    in_str = None
    while i < len(s):
        ch = s[i]
        if in_str:
            if ch == "\\":
                i += 1
            elif ch == in_str:
                in_str = None
        elif ch == '"':
            in_str = ch
        elif ch == "/" and s[i + 1] == "/":
            i = s.index("\n", i)
            continue
        elif ch == "'" and re.match(r"'(\\.|[^\\'])'", s[i:i + 4]):
            i += len(re.match(r"'(\\.|[^\\'])'", s[i:i + 4]).group(0)) - 1
        elif ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    raise ValueError("no end")


def close_call(s, at):
    """`at` is just past a call's '(': where its matching ')' is."""
    depth, i = 1, at
    while depth:
        if s[i] in "([{":
            depth += 1
        elif s[i] in ")]}":
            depth -= 1
        i += 1
    return i - 1


def convert(text, names):
    for name in names:
        m = re.search(r"fn %s\(&mut self, " % name, text)
        assert m, name
        sig_end = text.index("{", m.end())
        end = body_end(text, sig_end)
        sig = text[m.start():sig_end]
        sig = sig.replace("fn %s(&mut self, " % name, "fn %s(cx: &mut Cx, " % name, 1)
        close = sig.rindex(")")
        sig = sig[:close] + ", d: Dispatch<'_>" + sig[close:]
        body = text[sig_end:end]
        # calls to the others, first: they take the context and the dispatcher
        out, pos = [], 0
        for c in CALL.finditer(body):
            out.append(body[pos:c.start()])
            stop = close_call(body, c.end())
            out.append("Tree::%s(cx, %s, &mut *d)" % (c.group(1), body[c.end():stop]))
            pos = stop + 1
        out.append(body[pos:])
        body = "".join(out)
        body = re.sub(r"\bself\.", "cx.tree.", body)
        body = re.sub(r"\(self, ", "(&cx.tree, ", body)
        body = re.sub(r"\(self\)", "(&cx.tree)", body)
        text = text[:m.start()] + sig + body + text[end:]
    return text


for fname, names in FUNCS.items():
    p = os.path.join(src, fname)
    text = io.open(p, encoding="utf-8").read()
    text = convert(text, names)
    # callers elsewhere in the same file, from a Tree method: left for the compiler to name
    io.open(p, "w", encoding="utf-8", newline="\n").write(text)
    print("converted", fname, names)
