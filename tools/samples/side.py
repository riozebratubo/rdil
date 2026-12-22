"""Two shots side by side (DIL left, rdil middle, the differing pixels right), cropped to a box, scaled: a PNG to look at.

    python tools/samples/side.py <name> [x0 y0 x1 y1] [scale]
"""
import os
import sys
from PIL import Image

here = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
work = os.path.join(here, "build", "sample-shots")
name = sys.argv[1]
a = Image.open(os.path.join(work, f"{name}.dil.bmp")).convert("RGB")
b = Image.open(os.path.join(work, f"{name}.rdil.bmp")).convert("RGB")
box = tuple(int(v) for v in sys.argv[2:6]) if len(sys.argv) >= 6 else (0, 0, a.width, a.height)
scale = float(sys.argv[6]) if len(sys.argv) >= 7 else 1.0
a, b = a.crop(box), b.crop(box)
w, h = a.width, a.height
# a third panel: the pixels that differ, red on grey
d = Image.new("RGB", (w, h), (90, 90, 90))
pa, pb, pd = a.load(), b.load(), d.load()
for y in range(h):
    for x in range(w):
        if pa[x, y] != pb[x, y]:
            pd[x, y] = (255, 40, 40)
out = Image.new("RGB", (w * 3 + 16, h), (255, 0, 255))
out.paste(a, (0, 0))
out.paste(b, (w + 8, 0))
out.paste(d, (2 * w + 16, 0))
if scale != 1.0:
    out = out.resize((int(out.width * scale), int(out.height * scale)), Image.NEAREST)
p = os.path.join(work, f"{name}.side.png")
out.save(p)
print(p)
