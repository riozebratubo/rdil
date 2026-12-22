#!/usr/bin/env python3
"""R8: native C++ that several controls of controls write word for word, replaced by
its Rust everywhere it stands. Run again whenever a pair is added; a pair already applied
finds nothing. Kept as the record of what was ported by rule, not by hand.

    python tools/controls-dev/port/common_lines.py        (from the repository's root)
"""
import os

HERE = os.path.dirname(os.path.abspath(__file__))
CONTROLS = os.path.normpath(os.path.join(HERE, "..", "..", "..", "controls"))

PAIRS = [
    # whether anyone hears a signal (DIL: the holder's handler pointer, or a connect())
    ("return self.on_pressAndHold_ != nullptr || self.pressAndHold_signal().connected();", "return self.hears_press_and_hold();"),
    ("return self.on_doubleClicked_ != nullptr || self.doubleClicked_signal().connected();", "return self.hears_double_clicked();"),
    # the runtime's touch slop, in dp
    ("        return dil::drag_threshold(c) / (c.scale > 0.0f ? c.scale : 1.0f);\n",
     "        let c = self.c();\n        return f64::from(rdil_ui::input::drag_threshold(c) / (if c.scale > 0.0 { c.scale } else { 1.0 }));\n"),
    # an underlined letter's parts
    ("native { return dil::mnemonic::before(t); }", "native { return rdil_ui::mnemonic::before(&t); }"),
    ("native { return dil::mnemonic::letter(t); }", "native { return rdil_ui::mnemonic::letter(&t).to_string(); }"),
    ("native { return dil::mnemonic::shown(t); }", "native { return rdil_ui::mnemonic::shown(&t); }"),
    # how the focus came
    ("        return dil::focus_arrival() < 0;\n", "        return self.cx().tree.focus_arrival() < 0;\n"),
]


def main():
    for d, _, names in sorted(os.walk(CONTROLS)):
        for n in sorted(names):
            if not n.endswith(".dil"):
                continue
            p = os.path.join(d, n)
            s = open(p, encoding="utf-8").read()
            t = s
            for a, b in PAIRS:
                t = t.replace(a, b)
            if t != s:
                with open(p, "w", encoding="utf-8", newline="\n") as f:
                    f.write(t)
                print("changed %s" % os.path.relpath(p, CONTROLS).replace("\\", "/"))


if __name__ == "__main__":
    main()
