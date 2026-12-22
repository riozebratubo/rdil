"""Compares two directories of screenshots (tools/windows/preview-shots.ps1's
output) pixel for pixel.

    python tools/windows/compare-shots.py <before> <after> [--tolerance N] [--fraction F]

Exit 0 when every image in <before> has one in <after> that matches. By default
"match" is exact; --tolerance N allows each channel to differ by N on at most a
fraction F of the pixels (the GL against D3D11 comparison uses that).
"""
import argparse
import os
import sys

from PIL import Image, ImageChops


def compare(a_path, b_path, tolerance, fraction):
    a = Image.open(a_path).convert("RGB")
    b = Image.open(b_path).convert("RGB")
    if a.size != b.size:
        return False, f"size {a.size} vs {b.size}"
    diff = ImageChops.difference(a, b)
    bbox = diff.getbbox()
    if bbox is None:
        return True, "identical"
    # Per-pixel worst channel difference.
    px = diff.load()
    w, h = a.size
    over = 0
    worst = 0
    for y in range(h):
        for x in range(w):
            d = max(px[x, y])
            if d > worst:
                worst = d
            if d > tolerance:
                over += 1
    frac = over / float(w * h)
    ok = frac <= fraction
    return ok, f"{over} px ({frac * 100:.4f} %) differ by more than {tolerance}; worst {worst}; bbox {bbox}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("before")
    ap.add_argument("after")
    ap.add_argument("--tolerance", type=int, default=0)
    ap.add_argument("--fraction", type=float, default=0.0)
    args = ap.parse_args()

    bad = 0
    names = sorted(f for f in os.listdir(args.before) if f.lower().endswith((".bmp", ".png")))
    for name in names:
        other = os.path.join(args.after, name)
        if not os.path.exists(other):
            print(f"{name:32} MISSING in {args.after}")
            bad += 1
            continue
        ok, why = compare(os.path.join(args.before, name), other, args.tolerance, args.fraction)
        print(f"{name:32} {'ok  ' if ok else 'DIFF'} {why}")
        bad += 0 if ok else 1
    print(f"{len(names) - bad}/{len(names)} match")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
