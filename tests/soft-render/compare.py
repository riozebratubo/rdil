#!/usr/bin/env python3
"""How far two sets of pictures of the same screens are apart.

    python tests/soft-render/compare.py <dir a> <dir b> [--out <dir>] [--tol 0.02] [--strict]

For every PNG in both directories: how many pixels differ by more than the
tolerance (the distance dil::test::Bitmap::matches() uses: the four channels'
differences, summed, over 4 * 255), the largest distance, and the mean. With
--out, a picture of each pair is written there: a, b, and the differing pixels
in red over a faded copy of a.

The two renderers are not expected to agree to the pixel: an anti-aliased edge
is a pixel wide on both and worked out differently. What matters is that the
count stays a thin outline of what is drawn, and that no page is far apart;
--strict fails when any page has more than 2% of its pixels past the tolerance.
"""
import argparse
import os
import sys

from PIL import Image


def compare(path_a, path_b, tol, out):
    a = Image.open(path_a).convert("RGBA")
    b = Image.open(path_b).convert("RGBA")
    if a.size != b.size:
        return None
    pa, pb = a.load(), b.load()
    w, h = a.size
    over = 0
    worst = 0.0
    total = 0.0
    diff = Image.new("RGBA", a.size) if out else None
    pd = diff.load() if diff else None
    for y in range(h):
        for x in range(w):
            ca, cb = pa[x, y], pb[x, y]
            if ca[3] == 0 and cb[3] == 0:
                d = 0.0
            else:
                d = sum(abs(ca[i] - cb[i]) for i in range(4)) / (4 * 255.0)
            total += d
            worst = d if d > worst else worst
            far = d > tol
            over += far
            if pd is not None:
                if far:
                    pd[x, y] = (255, 0, 0, 255)
                else:
                    pd[x, y] = tuple(int(255 - (255 - c) * 0.35) for c in ca[:3]) + (255,)
    if out:
        sheet = Image.new("RGBA", (w * 3 + 16, h), (255, 255, 255, 255))
        sheet.paste(a, (0, 0))
        sheet.paste(b, (w + 8, 0))
        sheet.paste(diff, (w * 2 + 16, 0))
        sheet.save(os.path.join(out, os.path.basename(path_a)))
    return over, worst, total / (w * h), w * h


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("a")
    ap.add_argument("b")
    ap.add_argument("--out")
    ap.add_argument("--tol", type=float, default=0.02)
    ap.add_argument("--strict", action="store_true")
    args = ap.parse_args()
    if args.out:
        os.makedirs(args.out, exist_ok=True)
    names = sorted(n for n in os.listdir(args.a) if n.endswith(".png") and os.path.exists(os.path.join(args.b, n)))
    if not names:
        print("no picture is in both directories")
        return 1
    bad = 0
    print(f"{'page':<16} {'pixels past tol':>16} {'share':>8} {'worst':>7} {'mean':>8}")
    for n in names:
        r = compare(os.path.join(args.a, n), os.path.join(args.b, n), args.tol, args.out)
        if r is None:
            print(f"{n:<16} sizes differ")
            bad += 1
            continue
        over, worst, mean, px = r
        share = over / px
        bad += share > 0.02
        print(f"{n[:-4]:<16} {over:>16} {share:>7.2%} {worst:>7.3f} {mean:>8.5f}")
    return 1 if (args.strict and bad) else 0


if __name__ == "__main__":
    sys.exit(main())
