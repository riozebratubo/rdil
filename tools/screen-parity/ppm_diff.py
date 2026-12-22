"""Compares two binary PPM (P6) pictures of the same size: how many pixels differ by more
than a tolerance, and the largest channel difference. Used for DIL's and rdil's icon
sheets (tests/controls-core/icon_dtest.cpp's sheet-dil.ppm, tests/controls/icon_test.rs's).

    python ppm_diff.py a.ppm b.ppm [tolerance]
"""
import sys


def read_ppm(path):
    data = open(path, "rb").read()
    fields, at = [], 0
    while len(fields) < 4:
        while data[at:at + 1].isspace():
            at += 1
        if data[at:at + 1] == b"#":
            at = data.index(b"\n", at) + 1
            continue
        end = at
        while not data[end:end + 1].isspace():
            end += 1
        fields.append(data[at:end])
        at = end
    assert fields[0] == b"P6", f"{path}: not a P6 picture"
    w, h = int(fields[1]), int(fields[2])
    return w, h, data[at + 1:at + 1 + w * h * 3]


def main():
    a, b = read_ppm(sys.argv[1]), read_ppm(sys.argv[2])
    tol = int(sys.argv[3]) if len(sys.argv) > 3 else 1
    if a[:2] != b[:2]:
        print(f"sizes differ: {a[0]}x{a[1]} vs {b[0]}x{b[1]}")
        return 1
    w, h = a[:2]
    pa, pb = a[2], b[2]
    n, worst, first = 0, 0, None
    for i in range(w * h):
        m = max(abs(pa[i * 3 + k] - pb[i * 3 + k]) for k in range(3))
        worst = max(worst, m)
        if m > tol:
            n += 1
            if first is None:
                first = (i % w, i // w, m)
    print(f"{w}x{h}: {n} pixels differ by more than {tol}, worst {worst}" + (f", first at {first[0]},{first[1]} ({first[2]})" if first else ""))
    return 0 if n == 0 else 2


if __name__ == "__main__":
    sys.exit(main())
