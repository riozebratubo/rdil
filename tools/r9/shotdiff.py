"""Compares two screenshots (an app's --shot BMPs, DIL's and rdil's) pixel for pixel and
says where they differ.

    python tools/r9/shotdiff.py <a.bmp> <b.bmp> [--diff out.png]

Exit 0 when identical. Prints the count of differing pixels, the worst channel
difference and the bounding box; --diff writes red over a faded copy of <a>.
"""
import argparse
import sys

from PIL import Image, ImageChops


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("a")
    ap.add_argument("b")
    ap.add_argument("--diff")
    ap.add_argument("--tolerance", type=int, default=0)
    args = ap.parse_args()
    a = Image.open(args.a).convert("RGB")
    b = Image.open(args.b).convert("RGB")
    if a.size != b.size:
        print(f"size {a.size} vs {b.size}")
        return 2
    d = ImageChops.difference(a, b)
    bbox = d.getbbox()
    if bbox is None:
        print("identical")
        return 0
    px = d.load()
    w, h = a.size
    over = 0
    worst = 0
    for y in range(h):
        for x in range(w):
            m = max(px[x, y])
            worst = max(worst, m)
            if m > args.tolerance:
                over += 1
    print(f"{over} px differ (worst channel {worst}), box {bbox}, of {w}x{h}")
    if args.diff:
        out = Image.blend(a, Image.new("RGB", a.size, (255, 255, 255)), 0.7)
        o = out.load()
        for y in range(h):
            for x in range(w):
                if max(px[x, y]) > args.tolerance:
                    o[x, y] = (255, 0, 0)
        out.save(args.diff)
    return 0 if over == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
