#!/usr/bin/env python3
"""Path scripts for the parity check (run.ps1 -Paths): shapes built every way a Path is --
polygons convex and not, stars that cross themselves, rings with holes (nested, wound
either way), curves, arcs, SVG strings (some broken), dots, slivers and needles -- then
filled under both rules, stroked with every cap and join, and asked stroke_overlaps(),
under transforms and fringes. Seeded, so a run is repeatable.

    python gen_paths.py <out dir> [count] [seed]
"""
import math
import os
import random
import sys


def main():
    out = sys.argv[1]
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 400
    seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
    os.makedirs(out, exist_ok=True)
    rnd = random.Random(seed * 7919 + 13)

    def f(v):
        return "%.4f" % v

    def col():
        a = rnd.choice([255, 255, 128, rnd.randint(1, 254)])
        return str((a << 24) | rnd.randint(0, 0xFFFFFF))

    def poly(cx, cy, r, n, kind):
        pts = []
        for i in range(n):
            a = i * 2 * math.pi / n + rnd.uniform(-0.1, 0.1) * (kind == "jitter")
            rr = r
            if kind == "star":
                rr = r if i % 2 == 0 else r * rnd.uniform(0.2, 0.6)
            elif kind == "random":
                rr = r * rnd.uniform(0.3, 1.0)
            pts.append((cx + math.cos(a) * rr, cy + math.sin(a) * rr))
        if kind == "crossing":   # a star drawn in one stroke: it crosses itself
            pts = [(cx + math.cos(i * 4 * math.pi / n) * r, cy + math.sin(i * 4 * math.pi / n) * r) for i in range(n)]
        if rnd.random() < 0.5:
            pts.reverse()
        return pts

    def contour(lines, pts, close=True):
        lines.append("p_move %s %s" % (f(pts[0][0]), f(pts[0][1])))
        for x, y in pts[1:]:
            lines.append("p_line %s %s" % (f(x), f(y)))
        if close and rnd.random() < 0.85:
            lines.append("p_close")

    def svg():
        toks = []
        x, y = rnd.uniform(0, 300), rnd.uniform(0, 300)
        toks.append("M%s %s" % (f(x), f(y)))
        for _ in range(rnd.randint(1, 8)):
            c = rnd.choice("LlHhVvCcSsQqTtAaZz")
            if c in "Ll":
                toks.append("%s%s,%s" % (c, f(rnd.uniform(-80, 300)), f(rnd.uniform(-80, 300))))
            elif c in "HhVv":
                toks.append("%s%s" % (c, f(rnd.uniform(-80, 300))))
            elif c in "Cc":
                toks.append(c + " ".join(f(rnd.uniform(-50, 300)) for _ in range(6)))
            elif c in "SsQq":
                toks.append(c + " ".join(f(rnd.uniform(-50, 300)) for _ in range(4)))
            elif c in "Tt":
                toks.append(c + " ".join(f(rnd.uniform(-50, 300)) for _ in range(2)))
            elif c in "Aa":
                toks.append("%s%s %s %s %d%d %s %s" % (c, f(rnd.uniform(1, 90)), f(rnd.uniform(1, 90)), f(rnd.uniform(0, 360)),
                                                        rnd.randint(0, 1), rnd.randint(0, 1), f(rnd.uniform(-50, 300)), f(rnd.uniform(-50, 300))))
            else:
                toks.append(c)
            if rnd.random() < 0.05:
                toks.append(rnd.choice(["1e3", ".5.5", "-.25e-1", "x", "1,", "nan", "inf", "0x10"]))
        return "".join(t if rnd.random() < 0.5 else " " + t for t in toks)

    for si in range(count):
        L = []
        L.append("shared %s 0.5 0.5 7 %s %d" % (rnd.choice(["1", "1", "1.5", "0.75", "2"]), rnd.choice(["0.15", "0.3"]), rnd.randint(0, 1)))
        L.append("begin 0 0 640 480")
        for _ in range(rnd.randint(1, 6)):
            L.append("p_clear")
            if rnd.random() < 0.3:
                L.append("p_tol %s" % rnd.choice(["0.25", "0.1", "1", "0.0001", "3"]))
            k = rnd.random()
            cx, cy = rnd.uniform(40, 600), rnd.uniform(40, 440)
            r = rnd.choice([rnd.uniform(0.3, 3), rnd.uniform(3, 30), rnd.uniform(30, 200)])
            if k < 0.35:
                kind = rnd.choice(["regular", "jitter", "star", "random", "crossing"])
                contour(L, poly(cx, cy, r, rnd.choice([3, 4, 5, 6, 8, 12, 24, 60]), kind))
                # holes and islands, wound either way
                for _ in range(rnd.choice([0, 0, 1, 2, 3])):
                    contour(L, poly(cx + rnd.uniform(-r, r) * 0.3, cy + rnd.uniform(-r, r) * 0.3, r * rnd.uniform(0.1, 0.7), rnd.choice([3, 4, 6, 16]), rnd.choice(["regular", "star"])))
            elif k < 0.5:
                L.append("p_move %s %s" % (f(cx), f(cy)))
                for _ in range(rnd.randint(1, 5)):
                    j = rnd.random()
                    if j < 0.4:
                        L.append("p_quad %s %s %s %s" % (f(cx + rnd.uniform(-r, r)), f(cy + rnd.uniform(-r, r)), f(cx + rnd.uniform(-r, r)), f(cy + rnd.uniform(-r, r))))
                    elif j < 0.8:
                        L.append("p_cubic %s" % " ".join(f(c + rnd.uniform(-r, r)) for c in (cx, cy, cx, cy, cx, cy)))
                    else:
                        L.append("p_line %s %s" % (f(cx + rnd.uniform(-r, r)), f(cy + rnd.uniform(-r, r))))
                if rnd.random() < 0.7:
                    L.append("p_close")
            elif k < 0.62:
                L.append("p_move %s %s" % (f(cx), f(cy)))
                for _ in range(rnd.randint(1, 3)):
                    L.append("p_arc_to %s %s %s %s %s %d %d" % (f(cx + rnd.uniform(-r, r)), f(cy + rnd.uniform(-r, r)), f(rnd.uniform(0, r)), f(rnd.uniform(0, r)), f(rnd.uniform(-90, 360)), rnd.randint(0, 1), rnd.randint(0, 1)))
                if rnd.random() < 0.6:
                    L.append("p_close")
            elif k < 0.7:
                a0 = rnd.uniform(-360, 360)
                L.append("p_arc_centre %s %s %s %s %s" % (f(cx), f(cy), f(r), f(a0), f(a0 + rnd.uniform(-400, 400))))
                if rnd.random() < 0.5:
                    L.append("p_close")
            elif k < 0.85:
                L.append("p_svg " + svg())
            elif k < 0.88:
                # the heavy ones: many contours (holes found by bands), an area chart of
                # many points (an ear grid; across its base line, crossings; swept across)
                h = rnd.random()
                if h < 0.4:
                    for _ in range(rnd.randint(49, 160)):
                        x0, y0 = rnd.uniform(0, 600), rnd.uniform(0, 440)
                        s = rnd.uniform(2, 30)
                        contour(L, poly(x0, y0, s, rnd.choice([4, 6, 12]), rnd.choice(["regular", "star"])))
                else:
                    n = rnd.choice([80, 300, 1200])
                    base = rnd.uniform(200, 400)
                    xs = [i * 620.0 / n + 10 for i in range(n)]
                    ys = [base + math.sin(i * rnd.uniform(0.05, 0.9)) * rnd.uniform(5, 180) + rnd.uniform(-20, 20) for i in range(n)]
                    L.append("p_move %s %s" % (f(xs[0]), f(base)))
                    for x, y in zip(xs, ys):
                        L.append("p_line %s %s" % (f(x), f(y)))
                    L.append("p_line %s %s" % (f(xs[-1]), f(base)))
                    L.append("p_close")
            elif k < 0.93:
                # slivers and needles: under a pixel wide
                w = rnd.choice([0.1, 0.3, 0.7, 1.2])
                L.append("p_move %s %s" % (f(cx), f(cy)))
                L.append("p_line %s %s" % (f(cx + r * 3), f(cy + w)))
                L.append("p_line %s %s" % (f(cx + r * 3), f(cy + w * 2)))
                if rnd.random() < 0.5:
                    L.append("p_line %s %s" % (f(cx + r), f(cy + w * 40)))
                L.append("p_close")
            else:
                # dots: a move, and a line of no length
                L.append("p_move %s %s" % (f(cx), f(cy)))
                if rnd.random() < 0.7:
                    L.append("p_line %s %s" % (f(cx), f(cy)))
                if rnd.random() < 0.3:
                    L.append("p_close")
            if rnd.random() < 0.15:
                L.append("p_touching 1")
            L.append("p_dump")
            pushed = False
            if rnd.random() < 0.3:
                L.append(rnd.choice(["push_rot %s" % rnd.choice(["90", "30", "180"]), "push_xf 1.5 0 0 1.5 -20 -10", "push_xf 0.5 0 0 0.5 50 30"]))
                pushed = True
            faded = rnd.random() < 0.2
            if faded:
                L.append("push_op 0.5")
            for _ in range(rnd.choice([0, 0, 2, 6])):
                L.append("p_contains %s %s %d" % (f(cx + rnd.uniform(-r, r)), f(cy + rnd.uniform(-r, r)), rnd.randint(0, 1)))
            if rnd.random() < 0.25:
                L.append("p_split %d" % rnd.randint(0, 1))
                L.append("p_dump")
            if rnd.random() < 0.15:
                L.append("fill_stencil %s %d" % (col(), rnd.randint(0, 1)))
            if rnd.random() < 0.2:
                pat = [rnd.choice(["4", "2", "0", "1.5", "10", "0.001", "7"]) for _ in range(rnd.randint(1, 5))]
                L.append("p_dash %s %d %s" % (rnd.choice(["0", "3", "-5", "100.5"]), len(pat), " ".join(pat)))
                L.append("p_dump")
            if rnd.random() < 0.3:
                # through a gradient: every kind and spread, an ellipse, hard edges
                n = rnd.choice([1, 2, 3, 5])
                ats = sorted(rnd.uniform(-0.1, 1.1) for _ in range(n))
                if n > 1 and rnd.random() < 0.3:
                    ats[1] = ats[0]
                stops = " ".join("%s %s" % (f(a), col()) for a in ats)
                L.append("grad_begin %d %d %s %s %s %s %s %s %s %s %s %s %s %s %d %d %s" % (
                    rnd.randint(0, 2), rnd.randint(0, 2), f(cx - r), f(cy), f(cx + r), f(cy + rnd.uniform(-r, r)),
                    f(cx), f(cy), f(r * rnd.uniform(0.2, 1.5)), f(cx + rnd.uniform(-r, r) * 0.3), f(cy), f(r * rnd.uniform(0, 0.3)),
                    rnd.choice(["1", "1.5", "0.5"]), rnd.choice(["1", "0.7"]), rnd.randint(0, 360), rnd.randint(0, 1), "%d %s" % (n, stops)))
                L.append("fill_path %s %d" % (rnd.choice(["4294967295", "2164260863"]), rnd.randint(0, 1)))
                L.append("grad_end")
                if rnd.random() < 0.3:
                    L.append("tex_dump %d" % rnd.randint(1, 2))
            if rnd.random() < 0.01:
                for g in range(70):   # more gradients than a page has rows
                    L.append("grad_begin 0 0 0 0 100 0 0 0 1 0 0 0 1 1 0 0 2 0 %d 1 %d" % (g * 977 + 4278190080, 4278255360 + g))
                    L.append("rect_filled 0 0 10 10 4294967295 0 0 0 0 0 0")
                    L.append("grad_end")
                L.append("tex_dump 1")
                L.append("tex_dump 2")
            j = rnd.random()
            if j < 0.5:
                L.append("fill_path %s %d" % (col(), rnd.randint(0, 1)))
            if j > 0.3:
                L.append("stroke_path %s %s %d %d %s %d" % (col(), rnd.choice(["1", "0.5", "2", "6", "14", "0.2", "30"]), rnd.randint(0, 2), rnd.randint(0, 2), rnd.choice(["4", "1", "10", "1.5", "2.2"]), rnd.randint(0, 1)))
            if rnd.random() < 0.3:
                L.append("stroke_overlaps %s" % rnd.choice(["1", "4", "12", "40"]))
            if faded:
                L.append("pop_op")
            if pushed:
                L.append("pop_xf")
        with open(os.path.join(out, "p%04d.txt" % si), "w", newline="\n") as fh:
            fh.write("\n".join(L) + "\n")
    with open(os.path.join(out, "list.txt"), "w", newline="\n") as fh:
        for si in range(count):
            fh.write(os.path.abspath(os.path.join(out, "p%04d.txt" % si)) + "\n")
    print("%d path scripts in %s" % (count, out))


if __name__ == "__main__":
    main()
