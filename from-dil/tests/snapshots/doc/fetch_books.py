"""Fetches the books that are compared on this machine only, into books-local/.

All are in the public domain. The Standard Ebooks editions are CC0; the Project
Gutenberg ones carry Gutenberg's own licence text, which is one reason they are
not committed. What was recorded from them is in expected/books-local/.

    python -I fetch_books.py
"""
import io
import re
import subprocess
import sys
import urllib.request
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SE = "https://standardebooks.org"
BOOKS = {
    "origin": SE + "/ebooks/charles-darwin/the-origin-of-species/downloads/charles-darwin_the-origin-of-species.epub",
    "keats": SE + "/ebooks/john-keats/poetry/downloads/john-keats_poetry.epub",
    "pride": "https://www.gutenberg.org/ebooks/1342.epub3.images",
    "relativity": "https://www.gutenberg.org/ebooks/30155.epub3.images",
    "casmurro": "https://www.gutenberg.org/ebooks/55752.epub3.images",
}


def get(url):
    with urllib.request.urlopen(url, timeout=120) as r:
        return r.read()


def epub(url):
    if not url.startswith(SE):
        return get(url)
    # Standard Ebooks answers with a page that names the file.
    page = get(url + "?source=download").decode("utf-8", "replace")
    return get(SE + re.search(r'url=(/ebooks/[^"]+)', page).group(1))


def main(names):
    root = HERE / "books-local"
    for name in names or BOOKS:
        out = root / name
        if out.exists():
            print(name, "is there")
            continue
        data = epub(BOOKS[name])
        zipfile.ZipFile(io.BytesIO(data)).close()      # fails on a page that is not an EPUB
        root.mkdir(exist_ok=True)
        file = root / (name + ".epub")
        file.write_bytes(data)
        subprocess.run([sys.executable, "-I", str(HERE / "extract_book.py"), str(file), str(out)], check=True)
        file.unlink()
        print(name, len(data))


if __name__ == "__main__":
    main(sys.argv[1:])
