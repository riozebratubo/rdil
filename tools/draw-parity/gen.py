#!/usr/bin/env python3
"""Draw-list scripts for the parity check (run.ps1): random but seeded, so a run is
repeatable. Each script begins a list, then ops (draw_run.cpp's names and arguments):
primitives, gradients, borders, paths, layers with effects / rounded clips / variants /
projections, recordings and replays, blends, transforms, opacity, the damage tracker and
the colour under a point. Some numbers are NaN, infinities, quarter turns, zero sizes.

    python gen.py <out dir> [count] [seed]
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
    rnd = random.Random(seed)

    def num(lo=-40.0, hi=420.0):
        r = rnd.random()
        if r < 0.01:
            return rnd.choice(["nan", "inf", "-inf", "1e30"])
        if r < 0.15:
            return str(rnd.randint(int(lo), int(hi)))
        if r < 0.25:
            return str(rnd.randint(int(lo), int(hi)) + rnd.choice([0.5, 0.25, 0.125, 0.75]))
        return "%.4f" % rnd.uniform(lo, hi)

    def small(lo=0.0, hi=24.0):
        r = rnd.random()
        if r < 0.15:
            return "0"
        if r < 0.3:
            return str(rnd.randint(int(lo), int(hi)))
        return "%.3f" % rnd.uniform(lo, hi)

    def col():
        a = rnd.choice([0, 255, 255, 255, 128, rnd.randint(1, 254)])
        return str((a << 24) | rnd.randint(0, 0xFFFFFF))

    def corners():
        if rnd.random() < 0.4:
            return "0 0 0 0"
        if rnd.random() < 0.5:
            r = small()
            return " ".join([r] * 4)
        return " ".join(small() for _ in range(4))

    def pt():
        return num() + " " + num()

    def mat():
        k = rnd.random()
        if k < 0.3:
            return "1 0 0 1 %s %s" % (num(-30, 30), num(-30, 30))
        if k < 0.5:
            s = rnd.choice(["1.25", "1.5", "2", "0.5", "2.625", "-1"])
            return "%s 0 0 %s %s %s" % (s, s, num(-30, 30), num(-30, 30))
        if k < 0.65:
            return "0 1 -1 0 %s %s" % (num(0, 200), num(0, 200))   # a quarter turn
        a = rnd.uniform(0, 6.283)
        s = rnd.uniform(0.5, 2)
        return "%.5f %.5f %.5f %.5f %s %s" % (math.cos(a) * s, math.sin(a) * s, -math.sin(a) * s, math.cos(a) * s, num(-30, 30), num(-30, 30))

    def vp():
        return " ".join("%.3f" % rnd.uniform(-2, 2) for _ in range(16))

    def stops():
        n = rnd.choice([1, 2, 2, 3, 4, 5])
        ats = sorted(rnd.uniform(-0.1, 1.1) for _ in range(n))
        if rnd.random() < 0.3 and n >= 2:
            ats[1] = ats[0]   # a hard edge
        if rnd.random() < 0.2:
            rnd.shuffle(ats)  # as written, not sorted
        return str(n) + " " + " ".join("%.3f %s" % (a, col()) for a in ats)

    def poly():
        n = rnd.choice([3, 4, 5, 6, 8, 12, 2])
        cx, cy, r = rnd.uniform(0, 300), rnd.uniform(0, 300), rnd.uniform(1, 80)
        pts = []
        for i in range(n):
            a = i * 2 * math.pi / n
            pts.append("%.4f %.4f" % (cx + math.cos(a) * r, cy + math.sin(a) * r))
        return str(n) + " " + " ".join(pts)

    def open_poly():
        n = rnd.choice([2, 3, 5, 9])
        return str(n) + " " + " ".join(pt() for _ in range(n))

    def rect_args():
        x, y = rnd.uniform(-20, 380), rnd.uniform(-20, 380)
        w = rnd.choice([rnd.uniform(0, 4.6), rnd.uniform(4, 200), 1.0, 0.5, 2.625, 0.0])
        h = rnd.choice([rnd.uniform(0, 4.6), rnd.uniform(4, 200), 1.0, 1.25])
        return "%.4f %.4f %.4f %.4f" % (x, y, x + w, y + h)

    def plain_end_for(pass_):
        """A plain end_layer: no effect, opacity 1, no transform, no back; `pass_` -1 is the
        innermost open layer."""
        return " ".join([
            "end_layer", "0 0 0 0", "4278190080", "0", "-1 -1",   # effect: kind, radius, offset, colour, amount, program, custom
            "1",                                                  # alpha
            "0", "1 0 0 1 0 0",                                   # has_own, own
            "0", "0 0 0", "0 0 0 0", "0 0 0 0", "0 0",            # has_back, sampler hide round_clip, clip, radii, blend variant
            " ".join(["0"] * 16), "0 0",                          # vp, tex1 map_frame
            "0", "1 0 0 0 1 0 0 0 1", "0", "0 0 0 0",             # has_proj, proj, uv_offset, over
            str(pass_)])

    for si in range(count):
        lines = []
        add = lines.append
        if rnd.random() < 0.6:
            add("shared %s %s %s 7 %s %d" % (rnd.choice(["1", "1", "1.5", "0.75"]), small(0, 1), small(0, 1), rnd.choice(["0.15", "0.3", "0.05"]), rnd.randint(0, 1)))
        add("begin 0 0 %d %d" % (rnd.choice([320, 400, 640]), rnd.choice([240, 480])))
        stack = []   # what is open, innermost last: 'L' a layer, 'R' a recording
        for _ in range(rnd.randint(10, 60)):
            if rnd.random() < 0.06:
                # box shadows (RectangularShadow, a layer Shadow's Gaussian) and colour matrices
                j = rnd.random()
                if j < 0.4:
                    add("rect_shadow %s %s %s %s %s %s %s" % (rect_args(), pt(), small(0, 30), small(-5, 10), corners(), col(), rnd.choice(["1", "0", "2.625"])))
                elif j < 0.8:
                    add("gauss_shadow %s %s %s %s %s %d" % (rect_args(), corners(), small(0, 24), pt(), col(), rnd.randint(0, 1)))
                else:
                    add("cm %s %s %s %s %s %s %s %s" % (small(-1.2, 1.2), small(-1.2, 1.2), small(-1.2, 1.2), small(-0.2, 1.2), col(), small(0, 3), small(-0.2, 1.2), col()))
                continue
            k = rnd.random()
            if k < 0.12:
                add("rect_filled %s %s %s %d %d" % (rect_args(), col(), corners(), rnd.randint(-1, 1), rnd.randint(-1, 1)))
            elif k < 0.17:
                add("rect_grad %s %s %s %s %s" % (rect_args(), rect_args(), corners(), small(0, 360), stops()))
            elif k < 0.22:
                add("rect_bordered %s %s %s %s %s" % (rect_args(), corners(), small(0, 12), col(), col()))
            elif k < 0.25:
                add("rect %s %s %s %s" % (rect_args(), col(), corners(), small(0, 6)))
            elif k < 0.27:
                add("line %s %s %s %s" % (pt(), pt(), col(), small(0, 5)))
            elif k < 0.30:
                add("circle %s %s %s %d" % (pt(), small(0, 90), col(), rnd.choice([0, 0, 0, 3, 7, 40])))
            elif k < 0.32:
                add("tri %s %s %s %s" % (pt(), pt(), pt(), col()))
            elif k < 0.35:
                add("poly %s %s" % (col(), poly()))
            elif k < 0.37:
                add("poly_grad %s %s %s %s" % (pt(), pt(), stops(), poly()))
            elif k < 0.40:
                add("polyline %s %d %s %s" % (col(), rnd.randint(0, 1), small(0, 6), open_poly()))
            elif k < 0.42:
                add("image %d %s %s %s %s %s" % (rnd.choice([0, 3, 4, 9]), pt(), pt(), "0 0", "1 1", col()))
            elif k < 0.43:
                add("image_quad %d %s %s %s %s 0 0 1 0 1 1 0 1 %s" % (rnd.choice([3, 4]), pt(), pt(), pt(), pt(), col()))
            elif k < 0.47:
                add("path_clear")
                for _ in range(rnd.randint(1, 4)):
                    j = rnd.random()
                    if j < 0.3:
                        add("path_line %s" % pt())
                    elif j < 0.55:
                        a0 = rnd.uniform(-7, 7)
                        add("path_arc %s %s %.4f %.4f %d" % (pt(), small(0, 60), a0, a0 + rnd.uniform(-6.3, 6.3), rnd.choice([0, 0, 1, 5])))
                    elif j < 0.7:
                        add("path_rect %s %s" % (rect_args(), corners()))
                    elif j < 0.85:
                        add("path_quad %s %s %d" % (pt(), pt(), rnd.choice([0, 3])))
                    else:
                        add("path_cubic %s %s %s %d" % (pt(), pt(), pt(), rnd.choice([0, 5])))
                if rnd.random() < 0.5:
                    add("path_fill %s" % col())
                else:
                    add("path_stroke %s %d %s" % (col(), rnd.randint(0, 1), small(0, 5)))
            elif k < 0.49:
                add("prim_begin")
                for _ in range(3):
                    add("%s %s %s %s" % (rnd.choice(["prim_vtx", "prim_vtx_pm"]), pt(), "0.5 0.5", col()))
                add("prim_idx 0")
                add("prim_end")
            elif k < 0.53:
                add("push_clip %s %d" % (rect_args(), rnd.randint(0, 1)))
                stack.append("C")
            elif k < 0.55 and stack and stack[-1] == "C":
                add("pop_clip")
                stack.pop()
            elif k < 0.59:
                stack.append("X")
                j = rnd.random()
                if j < 0.5:
                    add("push_xf %s" % mat())
                elif j < 0.8:
                    add("push_rot %s" % rnd.choice(["90", "180", "-90", "270", "45", "%.3f" % rnd.uniform(-400, 400), "90.0004"]))
                else:
                    add("push_around %s %s" % (pt(), rnd.choice(["90", "30", "180"])))
            elif k < 0.61 and stack and stack[-1] == "X":
                add("pop_xf")
                stack.pop()
            elif k < 0.63:
                add("push_op %s" % rnd.choice(["0.5", "0", "1", "0.25", "%.3f" % rnd.uniform(-0.2, 1.2)]))
                stack.append("O")
            elif k < 0.64 and stack and stack[-1] == "O":
                add("pop_op")
                stack.pop()
            elif k < 0.655:
                add("push_tex %d" % rnd.choice([3, 4, 7]))
                stack.append("T")
            elif k < 0.665 and stack and stack[-1] == "T":
                add("pop_tex")
                stack.pop()
            elif k < 0.675:
                add("sampler %d" % rnd.randint(0, 2))
            elif k < 0.685:
                add("variant %d %s" % (rnd.randint(1, 10), vp()) if rnd.random() < 0.7 else "variant_none")
            elif k < 0.69:
                add("stencil %d" % rnd.randint(0, 5))
            elif k < 0.70:
                add("remap_uv %d %s" % (rnd.randint(0, 40), mat()))
            elif k < 0.75 and stack.count('L') < 4:
                add("begin_layer %s %d %d %d %d %d" % (rect_args(), rnd.choice([0, 0, 0, 64, 5000]), rnd.choice([0, 0, 0, 48]), rnd.randint(0, 1), int(rnd.random() < 0.15), rnd.choice([0, 0, 2, 4, 6])))
                stack.append('L')
            elif k < 0.81 and stack and stack[-1] == 'L':
                has_proj = int(rnd.random() < 0.2)
                proj = "1 0.1 5 0.05 1 3 0.0005 0.0003 1" if has_proj else "1 0 0 0 1 0 0 0 1"
                add("end_layer %d %s %s %s %s %s %d %d %s %d %s %d %d %d %d %s %s %d %d %s %d %d %d %s %d %s %d" % (
                    rnd.choice([0, 0, 1, 2, 6, 3]), small(0, 30), small(-5, 5), small(-5, 5), col(), small(-1, 1), rnd.choice([-1, 0]), rnd.choice([-1, 0]),
                    rnd.choice(["1", "0.5", "0", "1.5"]),
                    int(rnd.random() < 0.4), mat(),
                    int(rnd.random() < 0.7), rnd.randint(0, 2), int(rnd.random() < 0.1), int(rnd.random() < 0.3), rect_args(), corners(),
                    rnd.choice([0, 0, 0, 4, 6, 9, 17, 25]), rnd.choice([0, 0, 0, 4, 5, 6]), vp(), rnd.choice([0, 2, 4]), rnd.randint(0, 1),
                    has_proj, proj, rnd.randint(0, 1), rect_args() if rnd.random() < 0.2 else "0 0 0 0", -1))
                # a pass no layer has: DIL draws nothing for it (a pass of an open layer
                # that is not the innermost would unbalance its stacks, which DIL leaves
                # undefined)
                if rnd.random() < 0.05:
                    add(plain_end_for(99))
                stack.pop()
            elif k < 0.83:
                add("push_blend %d" % rnd.choice([1, 17, 25, 26]))
                stack.append("B")
            elif k < 0.84 and stack and stack[-1] == "B":
                add("pop_blend")
                stack.pop()
            elif k < 0.85:
                add("add_shader %s%d" % (rnd.choice("sggg"), rnd.randint(0, 3)))
            elif k < 0.855:
                add("add_custom %s 3 0 5 2 4 0 %d %d %d %s" % (" ".join(small(0, 2) for _ in range(16)), rnd.choice([-1, 0]), rnd.randint(1, 3), rnd.randint(1, 3), rnd.choice(["1", "2.625", "0"])))
            elif k < 0.86:
                add("tag_pass %d %d" % (rnd.choice([2, 4, 6]), rnd.randint(0, 4)))
            elif k < 0.89 and stack.count('R') < 2:
                add("record_begin")
                stack.append('R')
            elif k < 0.92 and stack and stack[-1] == 'R':
                j = rnd.random()
                if j < 0.75:
                    add("record_end %d %s" % (rnd.randint(0, 3), pt()))
                else:
                    add("record_drop")
                stack.pop()
            elif k < 0.94:
                add("%s %d %s" % (rnd.choice(["replay", "replay", "replay_fixed", "move_replayed"]), rnd.randint(0, 3), pt()))
            elif k < 0.95:
                add("note_texture %d" % rnd.choice([3, 4, 7, 0, 5000000]))
            elif k < 0.955:
                add("quiet %d" % rnd.randint(0, 1))
            elif k < 0.965:
                add("solid_at %s %s" % (pt(), col()))
            elif k < 0.975:
                add("keys")
            elif k < 0.985:
                add("misc %s %s %s %s %s %s %s" % (small(0, 300), small(0, 300), corners(), pt(), pt(), pt(), rnd.choice(["0", "90", "37.5", "180", "-90", "1e7"])))
            elif k < 0.99:
                add("dump")
            else:
                add("need_stencil %d" % rnd.randint(0, 3))
        plain_end = plain_end_for(-1)
        while stack:
            add({"R": "record_end 0 0 0", "L": plain_end, "C": "pop_clip", "X": "pop_xf", "O": "pop_op", "T": "pop_tex", "B": "pop_blend"}[stack.pop()])
        # the damage tracker over two or three frames of this list
        add("damage 640 480 0")
        add("damage 640 480 0")
        if rnd.random() < 0.5:
            add("damage_known %s" % rect_args())
            add("damage_age %d" % rnd.randint(0, 5))
            add("not_shown")
            add("damage 640 480 %d" % rnd.randint(0, 1))
        with open(os.path.join(out, "s%04d.txt" % si), "w", newline="\n") as f:
            f.write("\n".join(lines) + "\n")
    with open(os.path.join(out, "list.txt"), "w", newline="\n") as f:
        for si in range(count):
            f.write(os.path.abspath(os.path.join(out, "s%04d.txt" % si)) + "\n")
    print("%d scripts in %s" % (count, out))


if __name__ == "__main__":
    main()
