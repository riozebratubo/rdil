#!/usr/bin/env python3
"""Every `native { }` body of a controls library: where it is, how long, what it calls.

    python tools/controls-dev/natives.py [dir] [--symbols] [--bodies] [--todo]

dir defaults to from-dil/dil/controls (from the repository's root). Prints a line a file (bodies, lines of
native text) and the totals; --symbols adds every `dil::name` the bodies use, with how
many files use it; --bodies prints each body's header line; --todo lists the bodies that
still hold the marker `todo!("R8` (controls only).
"""
import os
import re
import sys
from collections import Counter

HEAD = re.compile(r'\bnative\s*\{')


def bodies(text):
    """(line number, header line, body text) of each native block of a file."""
    out = []
    pos = 0
    while True:
        m = HEAD.search(text, pos)
        if not m:
            break
        # (a comment that says `native {` is no block)
        line_start = text.rfind('\n', 0, m.start()) + 1
        before = text[line_start:m.start()]
        if '//' in before:
            pos = m.end()
            continue
        depth = 1
        i = m.end()
        n = len(text)
        while i < n and depth:
            ch = text[i]
            if ch == '{':
                depth += 1
            elif ch == '}':
                depth -= 1
            elif ch == '"':
                i += 1
                while i < n and text[i] != '"':
                    if text[i] == '\\':
                        i += 1
                    i += 1
            elif ch == "'" and i + 2 < n and (text[i + 2] == "'" or (text[i + 1] == '\\' and i + 3 < n and text[i + 3] == "'")):
                i += 3 if text[i + 2] == "'" else 4
                continue
            elif ch == '/' and i + 1 < n and text[i + 1] == '/':
                i = text.find('\n', i)
                if i < 0:
                    i = n
                continue
            elif ch == '/' and i + 1 < n and text[i + 1] == '*':
                i = text.find('*/', i) + 2
                continue
            i += 1
        # (the body's own place in the text comes last, for a tool that rewrites it)
        out.append((text.count('\n', 0, m.start()) + 1, text[line_start:m.end()].strip(), text[m.end():i - 1], m.end(), i - 1))
        pos = i
    return out


def main():
    args = [a for a in sys.argv[1:] if not a.startswith('--')]
    root = args[0] if args else 'from-dil/dil/controls'
    symbols, show, todo = '--symbols' in sys.argv, '--bodies' in sys.argv, '--todo' in sys.argv
    total_b = total_l = 0
    syms = Counter()
    for d, _, files in sorted(os.walk(root)):
        for fn in sorted(files):
            if not fn.endswith('.dil'):
                continue
            path = os.path.join(d, fn)
            text = open(path, encoding='utf-8').read()
            bs = bodies(text)
            if not bs:
                continue
            lines = sum(b[2].count('\n') + 1 for b in bs)
            total_b += len(bs)
            total_l += lines
            rel = os.path.relpath(path, root).replace('\\', '/')
            if todo:
                left = [b for b in bs if 'todo!("R8' in b[2]]
                if left:
                    print(f'{rel}: {len(left)} of {len(bs)} left')
                    for b in left:
                        print(f'    {b[0]}: {b[1]}')
                continue
            print(f'{rel}: {len(bs)} bodies, {lines} lines')
            if show:
                for b in bs:
                    print(f'    {b[0]}: {b[1]}  ({b[2].count(chr(10)) + 1})')
            for s in set(re.findall(r'\bdil::[A-Za-z_][A-Za-z0-9_:]*', '\n'.join(b[2] for b in bs))):
                syms[s] += 1
    print(f'{total_b} bodies, {total_l} lines of native text')
    if symbols:
        for s, n in sorted(syms.items(), key=lambda kv: (-kv[1], kv[0])):
            print(f'{n:4} {s}')


if __name__ == '__main__':
    main()
