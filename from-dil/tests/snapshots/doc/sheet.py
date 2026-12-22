"""Pictures of one input's pages side by side, to read them at a glance.

    python sheet.py out.png images/probes/inline.a [columns]
"""
import glob
import re
import sys

from PIL import Image, ImageDraw


def main(out, stem, columns=4):
    files = sorted(glob.glob(stem + ".p*.png"), key=lambda f: int(re.findall(r"\.p(\d+)\.png", f)[0]))
    pages = [Image.open(f).convert("RGB") for f in files]
    w, h = pages[0].size
    columns = min(int(columns), len(pages))
    rows = (len(pages) + columns - 1) // columns
    sheet = Image.new("RGB", (columns * (w + 6), rows * (h + 6)), (255, 0, 255))
    for i, page in enumerate(pages):
        x, y = i % columns * (w + 6), i // columns * (h + 6)
        sheet.paste(page, (x, y))
        ImageDraw.Draw(sheet).text((x + w - 18, y + 4), str(i), fill=(255, 0, 255))
    sheet.save(out)
    print(out, len(pages), "pages")


if __name__ == "__main__":
    main(*sys.argv[1:])
