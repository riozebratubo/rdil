"""Unpacks an EPUB into what doc_snapshot reads: the spine's chapters, numbered
in reading order, and images.txt with each picture's size. The pictures
themselves are not kept.

    python extract_book.py book.epub books/name
"""
import posixpath
import struct
import sys
import zipfile
from pathlib import Path
from xml.etree import ElementTree


def png_size(data):
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    return struct.unpack(">II", data[16:24])


def jpeg_size(data):
    if data[:2] != b"\xff\xd8":
        return None
    at = 2
    while at + 9 < len(data) and data[at] == 0xFF:
        marker = data[at + 1]
        if marker == 0xFF:
            at += 1
            continue
        if 0xC0 <= marker <= 0xCF and marker not in (0xC4, 0xC8, 0xCC):
            h, w = struct.unpack(">HH", data[at + 5:at + 9])
            return w, h
        at += 2 + struct.unpack(">H", data[at + 2:at + 4])[0]
    return None


def main(epub, out):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(epub) as z:
        container = ElementTree.fromstring(z.read("META-INF/container.xml"))
        opf_path = container.find(".//{*}rootfile").get("full-path")
        opf = ElementTree.fromstring(z.read(opf_path))
        base = posixpath.dirname(opf_path)
        items = {i.get("id"): i.get("href") for i in opf.findall(".//{*}manifest/{*}item")}
        for n, ref in enumerate(opf.findall(".//{*}spine/{*}itemref")):
            href = items[ref.get("idref")]
            data = z.read(posixpath.join(base, href))
            (out / f"{n:03d}-{posixpath.basename(href)}").write_bytes(data)
        sizes = []
        for name in sorted(z.namelist()):
            low = name.lower()
            size = (png_size(z.read(name)) if low.endswith(".png") else
                    jpeg_size(z.read(name)) if low.endswith((".jpg", ".jpeg")) else None)
            if size:
                sizes.append(f"{posixpath.basename(name)} {size[0]} {size[1]}\n")
        (out / "images.txt").write_bytes("".join(sizes).encode())


if __name__ == "__main__":
    main(*sys.argv[1:])
