#!/usr/bin/env python3
"""DECISIONS D61, run once (2026-12-08): the recompute takes the holder chain.

`flush_if`, `flush_level`, `update` and each `rep<N>_flush` of a generated component get
`up: &mut dyn <Name>Up` as their last parameter, and hand it on: to the components they
hold (`&mut <Name>With { this: self, up }`, as sync_if already does) and to
Component.onCompleted, which ran with `NoUp` and so could reach nobody. This script made
the change in rdilc/src/emit; it is kept as the record, as arrange_takes_cx.py is.

    python tools/rdilc-dev/flush_takes_up.py        (from the repository's root; refuses a second run)
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
EMIT = os.path.normpath(os.path.join(HERE, "..", "..", "rdilc", "src", "emit"))


def sub(path, pattern, repl, want=None, flags=0):
    p = os.path.join(EMIT, path)
    s = open(p, encoding="utf-8").read()
    t, n = re.subn(pattern, repl, s, flags=flags)
    if want is not None and n != want:
        sys.exit("%s: %r matched %d times, not %d" % (path, pattern, n, want))
    if n == 0:
        sys.exit("%s: %r matched nothing" % (path, pattern))
    open(p, "w", encoding="utf-8", newline="\n").write(t)
    print("%-18s %3d  %s" % (path, n, pattern[:70]))


def main():
    if "level: usize, up: &mut dyn {name}Up) -> bool {{\\n        if self.awake" in open(os.path.join(EMIT, "mod.rs"), encoding="utf-8").read():
        sys.exit("done already")
    # every call of a copy's flush ends `, level)`
    for f in ("mod.rs", "views.rs", "table_views.rs"):
        sub(f, r"(rep\{[nm]\}_flush\(cx, c[^)\"]*, level)\)", r"\1, up)")
    # ...and its definition
    sub("mod.rs", r"(fn rep\{n\}_flush\(&mut self, cx: &mut Cx, c: &Ctx\{kp\}, k\{n\}: usize, level: usize)\)", r"\1, up: &mut dyn {name}Up)", 1)
    # the components held: flushed with their holder as `up`
    sub("mod.rs", r"k\.flush_if\(cx, c, level\)", "k.flush_if(cx, c, level, &mut {name}With {{ this: self, up }})", 1)
    sub("blocks_more.rs", r"k\.flush_if\(cx, c, level\)", "k.flush_if(cx, c, level, &mut {name}With {{ this: self, up }})", 1)
    # the three functions
    sub("mod.rs", r"fn flush_level\(&mut self, cx: &mut Cx, c: &Ctx, level: usize\)", "fn flush_level(&mut self, cx: &mut Cx, c: &Ctx, level: usize, up: &mut dyn {name}Up)", 1)
    sub("mod.rs", r"pub fn flush_if\(&mut self, cx: &mut Cx, c: &Ctx, level: usize\)", "pub fn flush_if(&mut self, cx: &mut Cx, c: &Ctx, level: usize, up: &mut dyn {name}Up)", 1)
    sub("mod.rs", r"fn update\(&mut self, cx: &mut Cx, c: &Ctx\)", "fn update(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up)", 1)
    sub("mod.rs", r"self\.flush_level\(cx, c, (level|0|pass)\)", r"self.flush_level(cx, c, \1, up)")
    sub("mod.rs", r"self\.update\(cx, c\)", "self.update(cx, c, up)")
    # a component driven without its holder (created while running): nobody above it
    sub("handles.rs", r"self\.flush_if\(cx, c, level\)", "self.flush_if(cx, c, level, &mut NoUp)", 1)


if __name__ == "__main__":
    main()
