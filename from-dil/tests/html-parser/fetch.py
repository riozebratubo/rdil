"""Gets web-platform-tests' tree construction files (BSD-3-Clause) into
wpt-resources/, which git ignores.

    python fetch.py
"""
import json
import urllib.request
from pathlib import Path

LIST = "https://api.github.com/repos/web-platform-tests/wpt/contents/html/syntax/parsing/resources"
OUT = Path(__file__).resolve().parent / "wpt-resources"


def get(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "fetch"}), timeout=60) as r:
        return r.read()


def main():
    OUT.mkdir(exist_ok=True)
    for entry in json.loads(get(LIST)):
        name = entry["name"]
        if name.endswith(".dat") and name == Path(name).name:
            (OUT / name).write_bytes(get(entry["download_url"]))
            print(name)


if __name__ == "__main__":
    main()
