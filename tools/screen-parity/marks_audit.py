#!/usr/bin/env python3
"""Where dilc and rdilc disagree about what a bound write marks: for every slot of every
screen of the last run, whether each side's recompute block marks (relayout / repaint /
rearrange), and whether only when the value changed. Both name a slot alike, so the
generated files can be compared block by block.

    python marks_audit.py [screen ...] [--show]

Grouped by what differs and the slot's element and field; --show prints both blocks of the
first of each group.
"""
import glob
import os
import re
import sys

here = os.path.dirname(os.path.abspath(__file__))
# (SCREEN_OUT: another run's folder, e.g. out-controls/material for controls.ps1's)
OUT = os.environ.get("SCREEN_OUT") or os.path.join(here, "out")
args = [a for a in sys.argv[1:] if not a.startswith("--")]
show = "--show" in sys.argv


def block(text, at):
    """The {...} starting at or after `at`."""
    i = text.index("{", at)
    depth, j, n = 0, i, len(text)
    while j < n:
        c = text[j]
        if c == '"':
            j += 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return text[i:j + 1]
        j += 1
    return text[i:]


MARK = re.compile(r"\b(relayout|repaint_first|repaint_all|repaint|rearrange)\b")
CPP = re.compile(r"if \([\w.\->\[\]]*dirty_\.test\((\w+)_g::(\w+)\)\)")
RS = re.compile(r"if [\w.\[\]]*dirty\.test\((\w+)_g::(\w+)\) \{")


def classify(body, cpp):
    marks = sorted({m.replace("_first", "") for m in MARK.findall(body)})
    if not marks:
        return "no mark"
    guarded = "set_changed" in body or "dil_same" in body or (cpp and "!= dil_v_" in body) or "current_index != dil_v" in body
    return ("on change: " if guarded else "always: ") + "+".join(marks)


def blocks(text, rx, cpp):
    """Every body a slot's test guards, together: a slot may be tested more than once."""
    out = {}
    for m in rx.finditer(text):
        comp = m.group(1).replace("_", "").lower()
        if cpp and not text[m.end():m.end() + 80].lstrip().startswith("{"):
            continue
        b = block(text, m.end() - (0 if cpp else 1))
        key = (comp, m.group(2))
        out[key] = out.get(key, "") + b
    return {k: (classify(b, cpp), b) for k, b in out.items()}


found = {}
compared = 0
for rs in sorted(glob.glob(os.path.join(OUT, "rs", "src", "*.rs"))):
    screen = os.path.basename(rs)[:-3]
    if args and screen not in args:
        continue
    cpp = os.path.join(OUT, "gen", screen + ".dil.cpp")
    if not os.path.exists(cpp):
        continue
    a = blocks(open(cpp, encoding="utf-8", errors="replace").read(), CPP, True)
    b = blocks(open(rs, encoding="utf-8", errors="replace").read(), RS, False)
    for key in a.keys() & b.keys():
        compared += 1
        if a[key][0] != b[key][0]:
            slot = re.sub(r"^[BS]\d*_", "", key[1])
            group = (a[key][0], b[key][0], re.sub(r"^n\d+_", "", slot))
            found.setdefault(group, []).append((screen, key[1], a[key][1], b[key][1]))
print("%d slots compared, %d differ in %d groups" % (compared, sum(map(len, found.values())), len(found)))
for (d, r, field), where in sorted(found.items(), key=lambda x: (x[0][0], x[0][1], -len(x[1]))):
    print("dil [%s] rdil [%s] %s: %d, e.g. %s %s" % (d, r, field, len(where), where[0][0], where[0][1]))
    if show:
        print("--- dil\n" + where[0][2][:900] + "\n--- rdil\n" + where[0][3][:900] + "\n")
# ---- handlers: how often each marks, by kind (both name them h<N>) ----
CPP_H = re.compile(r"^(?:\w[\w:<> ]*? )?(\w+)::h(\d+)_\(", re.M)
RS_H = re.compile(r"^    (?:pub )?fn h(\d+)\(", re.M)
RS_IMPL = re.compile(r"^impl (\w+) \{", re.M)


def count(body):
    got = [m.replace("_first", "") for m in MARK.findall(body)]
    return " ".join("%s*%d" % (k, got.count(k)) for k in sorted(set(got))) or "no mark"


handlers, bad = 0, {}
for rs in sorted(glob.glob(os.path.join(OUT, "rs", "src", "*.rs"))):
    screen = os.path.basename(rs)[:-3]
    cpp = os.path.join(OUT, "gen", screen + ".dil.cpp")
    if (args and screen not in args) or not os.path.exists(cpp):
        continue
    ct = open(cpp, encoding="utf-8", errors="replace").read()
    rt = open(rs, encoding="utf-8", errors="replace").read()
    a = {(m.group(1).split("::")[-1].lower(), m.group(2)): block(ct, m.end()) for m in CPP_H.finditer(ct)}
    impls = [(m.start(), m.group(1).lower()) for m in RS_IMPL.finditer(rt)]
    b = {}
    for m in RS_H.finditer(rt):
        comp = next((n for at, n in reversed(impls) if at < m.start()), "")
        b[(comp, m.group(1))] = block(rt, m.end())
    for key in a.keys() & b.keys():
        handlers += 1
        if count(a[key]) != count(b[key]):
            bad.setdefault((count(a[key]), count(b[key])), []).append((screen, "h" + key[1], a[key], b[key]))
print("%d handlers compared, %d differ in %d groups" % (handlers, sum(map(len, bad.values())), len(bad)))
for (d, r), where in sorted(bad.items()):
    print("dil [%s] rdil [%s]: %d, e.g. %s" % (d, r, len(where), ", ".join("%s %s" % w[:2] for w in where[:4])))
    if show:
        print("--- dil\n" + where[0][2][:900] + "\n--- rdil\n" + where[0][3][:900] + "\n")
