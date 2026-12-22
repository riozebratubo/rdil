#!/usr/bin/env python3
"""Makes the WebPs webp-test decodes, and the reference each has to match.

Every file is written beside one .rgba per frame holding what Pillow's decoder
(libwebp's WebPAnimDecoder, composed) makes of it, and a .txt with the size,
the frame count and the durations. DIL's decoder does what libwebp does to the
bit, so the test asks for an exact match.

    python tests/media-image-formats/make-webps.py <out-dir>
"""
import io
import math
import os
import struct
import sys

from PIL import Image, ImageDraw, ImageSequence


def reference(path, out_dir, name):
    im = Image.open(path)
    frames, delays = 0, []
    for frame in ImageSequence.Iterator(im):
        rgba = frame.convert("RGBA")
        with open(os.path.join(out_dir, f"{name}.{frames}.rgba"), "wb") as f:
            f.write(rgba.tobytes())
        delays.append(frame.info.get("duration", 0))
        frames += 1
    with open(os.path.join(out_dir, f"{name}.txt"), "w", encoding="ascii") as f:
        f.write(f"{im.size[0]} {im.size[1]} {frames}\n")
        f.write(" ".join(str(int(d)) for d in delays) + "\n")
    return name


def photo(w, h, seed=0):
    """Smooth gradients, edges and texture: what exercises every VP8 mode."""
    im = Image.new("RGB", (w, h))
    px = im.load()
    for y in range(h):
        for x in range(w):
            r = int(127 + 127 * math.sin((x + seed) / 7.0) * math.cos(y / 11.0))
            g = (x * 255 // max(1, w - 1) + seed * 13) % 256
            b = (y * 255 // max(1, h - 1) ^ (x * 3)) % 256
            px[x, y] = (r, g, b)
    if w >= 8 and h >= 8:
        d = ImageDraw.Draw(im)
        d.rectangle([w // 5, h // 4, w // 2, h // 2], fill=(250, 30, 30))
        d.ellipse([w // 2, h // 3, w - 3, h - 3], outline=(0, 0, 0), width=3)
        d.line([0, h - 1, w - 1, 0], fill=(255, 255, 255), width=2)
    return im


def with_alpha(im):
    w, h = im.size
    a = Image.new("L", (w, h))
    ap = a.load()
    for y in range(h):
        for x in range(w):
            ap[x, y] = max(0, min(255, int(255 * (x / max(1, w - 1)) + (y % 17) * 3 - 20)))
    out = im.convert("RGBA")
    out.putalpha(a)
    # Some fully transparent and some fully opaque regions.
    d = ImageDraw.Draw(out)
    d.rectangle([0, 0, w // 6, h // 6], fill=(10, 200, 10, 0))
    d.rectangle([w - w // 5, h - h // 5, w - 1, h - 1], fill=(10, 10, 200, 255))
    return out


def chunk(tag, body):
    return tag + struct.pack("<I", len(body)) + body + (b"\0" if len(body) & 1 else b"")


def riff(body):
    return b"RIFF" + struct.pack("<I", 4 + len(body)) + b"WEBP" + body


def payload(im, tag, **kw):
    """The bitstream chunk Pillow writes for `im` (a simple-format file)."""
    buf = io.BytesIO()
    im.save(buf, "WEBP", **kw)
    data = buf.getvalue()
    p = 12
    while p + 8 <= len(data):
        t = data[p:p + 4]
        n = struct.unpack("<I", data[p + 4:p + 8])[0]
        if t == tag:
            return data[p + 8:p + 8 + n]
        p += 8 + n + (n & 1)
    raise SystemExit(f"no {tag} in what Pillow wrote")


def filtered(alpha, w, h, method):
    """The alpha plane with WebP's spatial filter `method` applied."""
    out = bytearray(w * h)
    for y in range(h):
        for x in range(w):
            a = alpha[y * w + x]
            if method == 0:
                pred = 0
            elif y == 0 and x == 0:
                pred = 0
            elif y == 0:
                pred = alpha[x - 1]
            elif x == 0:
                pred = alpha[(y - 1) * w]
            elif method == 1:
                pred = alpha[y * w + x - 1]
            elif method == 2:
                pred = alpha[(y - 1) * w + x]
            else:
                l, t, tl = alpha[y * w + x - 1], alpha[(y - 1) * w + x], alpha[(y - 1) * w + x - 1]
                pred = max(0, min(255, l + t - tl))
            out[y * w + x] = (a - pred) & 0xFF
    return bytes(out)


def crafted(out):
    made = []
    w, h = 41, 27
    rgb = photo(w, h, 12)
    vp8 = payload(rgb, b"VP8 ", quality=70)
    alpha = bytes(max(0, min(255, (x * 7 + y * 11) % 300 - 20)) for y in range(h) for x in range(w))
    for method in range(4):
        planes = filtered(alpha, w, h, method)
        # Raw.
        alph = bytes([method << 2]) + planes
        vp8x = chunk(b"VP8X", bytes([0x10, 0, 0, 0]) + (w - 1).to_bytes(3, "little") + (h - 1).to_bytes(3, "little"))
        name = f"alph_raw_f{method}"
        with open(os.path.join(out, name + ".webp"), "wb") as f:
            f.write(riff(vp8x + chunk(b"ALPH", alph) + chunk(b"VP8 ", vp8)))
        made.append(reference(os.path.join(out, name + ".webp"), out, name))
        # Compressed: a headerless VP8L stream whose green is the filtered plane.
        g = Image.frombytes("L", (w, h), planes)
        z = Image.new("L", (w, h), 0)
        vp8l = payload(Image.merge("RGB", (z, g, z)), b"VP8L", lossless=True)
        alph = bytes([1 | (method << 2)]) + vp8l[5:]
        name = f"alph_lossless_f{method}"
        with open(os.path.join(out, name + ".webp"), "wb") as f:
            f.write(riff(vp8x + chunk(b"ALPH", alph) + chunk(b"VP8 ", vp8)))
        made.append(reference(os.path.join(out, name + ".webp"), out, name))

    # Blended, semi-transparent partial frames over an opaque first frame,
    # with each kind of disposal before them.
    cw, ch = 48, 40
    frames = [((0, 0), photo(cw, ch, 1).convert("RGBA"), 0x02, False)]   # no blend, keep
    for k, (x, y, fw, fh, flags) in enumerate([(4, 6, 20, 18, 0x00),      # blend, keep
                                                (10, 2, 30, 22, 0x01),    # blend, dispose
                                                (16, 12, 26, 20, 0x00),   # blend after a dispose
                                                (0, 20, 48, 20, 0x03),    # no blend, dispose
                                                (2, 18, 30, 16, 0x00)]):  # blend after that
        f = Image.new("RGBA", (fw, fh))
        px = f.load()
        for yy in range(fh):
            for xx in range(fw):
                px[xx, yy] = ((xx * 40 + k * 50) % 256, (yy * 30) % 256, (k * 70) % 256,
                              [0, 60, 128, 200, 255][(xx + yy + k) % 5])
        lossy = k % 2 == 1
        frames.append(((x, y), f, flags, lossy))
    body = chunk(b"VP8X", bytes([0x12, 0, 0, 0]) + (cw - 1).to_bytes(3, "little") + (ch - 1).to_bytes(3, "little"))
    body += chunk(b"ANIM", bytes([255, 255, 255, 255, 0, 0]))
    for (x, y), im, flags, lossy in frames:
        fw, fh = im.size
        head = (x // 2).to_bytes(3, "little") + (y // 2).to_bytes(3, "little") + \
               (fw - 1).to_bytes(3, "little") + (fh - 1).to_bytes(3, "little") + \
               (70).to_bytes(3, "little") + bytes([flags])
        if lossy:
            a = im.getchannel("A").tobytes()
            sub = chunk(b"ALPH", bytes([0]) + a) + chunk(b"VP8 ", payload(im.convert("RGB"), b"VP8 ", quality=80))
        else:
            sub = chunk(b"VP8L", payload(im, b"VP8L", lossless=True, exact=True))
        body += chunk(b"ANMF", head + sub)
    name = "anim_blend_crafted"
    with open(os.path.join(out, name + ".webp"), "wb") as f:
        f.write(riff(body))
    made.append(reference(os.path.join(out, name + ".webp"), out, name))
    return made


def main():
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    made = []

    def save(name, im, **kw):
        path = os.path.join(out, name + ".webp")
        im.save(path, "WEBP", **kw)
        made.append(reference(path, out, name))

    # Lossy: sizes that are and are not whole macroblocks, odd and even, and
    # qualities from coarse (heavy loop filtering, segments) to fine.
    save("lossy_q75", photo(96, 64), quality=75)
    save("lossy_q10", photo(97, 61, 3), quality=10)
    save("lossy_q100", photo(33, 47, 5), quality=100)
    save("lossy_tiny", photo(1, 1), quality=80)
    save("lossy_thin", photo(3, 40, 2), quality=60)
    save("lossy_m0", photo(130, 70, 9), quality=50, method=0)
    save("lossy_m6", photo(64, 130, 11), quality=35, method=6)
    save("lossy_big", photo(320, 200, 4), quality=85)
    save("lossy_alpha", with_alpha(photo(80, 50, 6)), quality=70)
    save("lossy_alpha_q20", with_alpha(photo(45, 33, 8)), quality=20, alpha_quality=40)

    # Lossless: a photo (predictor, cross-colour, subtract-green, cache), a
    # palette picture (colour indexing with pixel bundling), and alpha.
    save("lossless_photo", photo(70, 45, 1), lossless=True)
    save("lossless_alpha", with_alpha(photo(51, 37, 2)), lossless=True)
    pal = Image.new("RGB", (63, 29))
    d = ImageDraw.Draw(pal)
    for i in range(9):
        d.rectangle([i * 7, 0, i * 7 + 6, 28], fill=[(255, 0, 0), (0, 255, 0), (0, 0, 255),
                                                      (255, 255, 0), (0, 0, 0), (255, 255, 255),
                                                      (128, 0, 128), (0, 128, 128), (90, 90, 90)][i])
    save("lossless_palette", pal, lossless=True)
    two = Image.new("RGB", (37, 9), (0, 0, 0))
    ImageDraw.Draw(two).rectangle([5, 2, 30, 6], fill=(255, 255, 255))
    save("lossless_2colour", two, lossless=True)
    save("lossless_m0", photo(40, 40, 7), lossless=True, method=0)
    save("lossless_m6", photo(40, 40, 7), lossless=True, method=6, quality=100)

    # Animations: full frames, partial frames over what is there, alpha
    # blending, and frames kept apart (no blend, dispose to background).
    frames = []
    for k in range(5):
        f = photo(60, 40, k * 5).convert("RGBA")
        frames.append(f)
    path = os.path.join(out, "anim_full.webp")
    frames[0].save(path, "WEBP", save_all=True, append_images=frames[1:],
                   duration=[80, 120, 40, 200, 100], loop=0, quality=70)
    made.append(reference(path, out, "anim_full"))

    moving = []
    for k in range(6):
        f = Image.new("RGBA", (64, 48), (0, 0, 0, 0))
        d = ImageDraw.Draw(f)
        d.ellipse([k * 8, 10, k * 8 + 20, 30], fill=(255, 128, 0, 200))
        d.rectangle([40 - k * 5, 30, 50 - k * 5, 44], fill=(0, 100, 255, 255))
        moving.append(f)
    path = os.path.join(out, "anim_alpha.webp")
    moving[0].save(path, "WEBP", save_all=True, append_images=moving[1:],
                   duration=60, loop=0, lossless=True)
    made.append(reference(path, out, "anim_alpha"))

    path = os.path.join(out, "anim_minimised.webp")
    moving[0].save(path, "WEBP", save_all=True, append_images=moving[1:],
                   duration=60, loop=3, quality=80, minimize_size=True, allow_mixed=True)
    made.append(reference(path, out, "anim_minimised"))

    kept = []
    base = photo(50, 50, 2).convert("RGBA")
    for k in range(4):
        f = base.copy()
        ImageDraw.Draw(f).rectangle([k * 10, k * 10, k * 10 + 12, k * 10 + 12], fill=(255, 255, 255, 255))
        kept.append(f)
    path = os.path.join(out, "anim_kmax.webp")
    kept[0].save(path, "WEBP", save_all=True, append_images=kept[1:],
                 duration=[10, 0, 30, 70], loop=0, quality=60, kmin=1, kmax=2)
    made.append(reference(path, out, "anim_kmax"))

    # What Pillow's encoder never writes, put together by hand from pieces it
    # does write: raw and filtered alpha planes, and blended partial frames.
    made.extend(crafted(out))

    with open(os.path.join(out, "list.txt"), "w", encoding="ascii") as f:
        f.write("\n".join(made) + "\n")
    for m in made:
        print("made", m)


if __name__ == "__main__":
    main()
