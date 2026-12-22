"""Where two 24-bit BMPs differ (R12's picture checks): the count, the bounding box and the
first few pixels, DIL's then rdil's.

    python3 -I tools/macos/bmpdiff.py a.bmp b.bmp
"""
import struct
import sys


def load(path):
    b = open(path, "rb").read()
    w, h = struct.unpack("<ii", b[18:26])
    stride = (w * 3 + 3) & ~3
    return w, h, stride, b[54:]


def main():
    wa, ha, sa, a = load(sys.argv[1])
    wb, hb, sb, b = load(sys.argv[2])
    if (wa, ha) != (wb, hb):
        print(f"sizes differ: {wa}x{ha} and {wb}x{hb}")
        return 1
    diff = []
    for y in range(ha):
        row = (ha - 1 - y) * sa
        for x in range(wa):
            i = row + x * 3
            if a[i:i + 3] != b[i:i + 3]:
                diff.append((x, y, a[i:i + 3][::-1].hex(), b[i:i + 3][::-1].hex()))
    if not diff:
        print("identical")
        return 0
    xs = [d[0] for d in diff]
    ys = [d[1] for d in diff]
    print(f"{len(diff)} px differ, in x {min(xs)}..{max(xs)}, y {min(ys)}..{max(ys)}")
    for d in diff[:8]:
        print(f"  {d[0]},{d[1]}: {d[2]} {d[3]}")
    return 1


sys.exit(main())
