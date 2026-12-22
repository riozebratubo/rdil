"""Checks the links of rdil's docs: every relative link names a file that exists, and every
#anchor names a heading of the file it points at (GitHub's slugs).

    python tools/docs/check_links.py                 # docs/**, README.md, *.md
    python tools/docs/check_links.py docs/TESTING.md # some files
    python tools/docs/check_links.py --fix-anchors   # also rewrite an anchor that differs only
                                                     # by DIL -> rdil wording to the heading's slug

Links into code fences are not read. A link outside rdil (DIL's tree) is checked for the
file only.
"""

import os
import re
import sys

RUST = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def slug(heading):
    s = heading.strip().lower()
    s = re.sub(r"<[^>]+>", "", s)
    s = re.sub(r"[`*_~\[\]()]", lambda m: "" if m.group(0) != "_" else "_", s)
    s = re.sub(r"\]\([^)]*\)", "", s)
    s = re.sub(r"[^\w\- ]", "", s, flags=re.U)
    return s.replace(" ", "-")


def anchors(path):
    out, seen = set(), {}
    text = open(path, encoding="utf-8").read()
    text = re.sub(r"```.*?```", "", text, flags=re.S)
    for m in re.finditer(r"^#{1,6}\s+(.*?)\s*#*\s*$", text, re.M):
        h = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", m.group(1))
        base = slug(h)
        n = seen.get(base, 0)
        seen[base] = n + 1
        out.add(base if n == 0 else f"{base}-{n}")
    for m in re.finditer(r'<a\s+(?:name|id)="([^"]+)"', text):
        out.add(m.group(1))
    return out


def links(path):
    text = open(path, encoding="utf-8").read()
    clean = re.sub(r"```.*?```", lambda m: "\n" * m.group(0).count("\n"), text, flags=re.S)
    clean = re.sub(r"`[^`\n]*`", lambda m: " " * len(m.group(0)), clean)
    for m in re.finditer(r"\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)", clean):
        yield clean.count("\n", 0, m.start()) + 1, m.group(1)


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    fix = "--fix-anchors" in sys.argv
    if args:
        files = [os.path.join(RUST, a) if not os.path.isabs(a) else a for a in args]
    else:
        files = [os.path.join(RUST, f) for f in os.listdir(RUST) if f.endswith(".md")]
        for d, _, fs in os.walk(os.path.join(RUST, "docs")):
            files += [os.path.join(d, f) for f in fs if f.endswith(".md")]
    cache = {}
    bad = 0
    for f in sorted(files):
        fixes = []
        for line, target in links(f):
            if re.match(r"^[a-z]+:", target) or target.startswith("mailto:"):
                continue
            file_part, _, anchor = target.partition("#")
            dest = os.path.normpath(os.path.join(os.path.dirname(f), file_part)) if file_part else f
            if not os.path.exists(dest):
                print(f"{os.path.relpath(f, RUST)}:{line}: no file {file_part}")
                bad += 1
                continue
            if not anchor or not dest.endswith(".md") or not os.path.normpath(dest).startswith(RUST):
                continue
            if dest not in cache:
                cache[dest] = anchors(dest)
            if anchor in cache[dest]:
                continue
            # the headings said DIL where they say rdil now, and C++ (slug "c") where they say Rust
            guesses = [
                anchor.replace("-dil-", "-rdil-").replace("dil-", "rdil-", 1) if anchor.startswith("dil-") else anchor.replace("-dil-", "-rdil-").replace("-dil", "-rdil"),
                re.sub(r"(^|-)c(-|$)", r"\1rust\2", anchor),
                re.sub(r"(^|-)c(-|$)", r"\1rust\2", anchor).replace("-dil-", "-rdil-"),
            ]
            guess = next((g for g in guesses if g in cache[dest]), None)
            if fix and guess:
                fixes.append((target, file_part + "#" + guess))
                continue
            print(f"{os.path.relpath(f, RUST)}:{line}: no anchor #{anchor} in {os.path.relpath(dest, RUST)}")
            bad += 1
        if fixes:
            text = open(f, encoding="utf-8").read()
            for a, b in fixes:
                text = text.replace("](" + a + ")", "](" + b + ")")
            open(f, "w", encoding="utf-8", newline="\n").write(text)
            print(f"{os.path.relpath(f, RUST)}: {len(fixes)} anchors fixed")
    print(f"{bad} broken")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
