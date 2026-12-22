"""Generic functions by what all their copies weigh: where a shared body would pay.

  python tools/size/generics.py <file.map> [n]           bytes left in a Windows exe
  python tools/size/generics.py --lines <llvm-lines.txt> [n]   IR lines before optimization

The map is winmap.py's (-Clink-arg=/MAP:); a function is the gap to the next symbol. The names are
demangled (the NDK's llvm-cxxfilt) and their type arguments, crate hashes and closure numbers
dropped, so each generic is one row: copies, bytes, the largest copy. `cargo llvm-lines` prints a
row a generic already, but sorted by the biggest function: --lines sorts those with copies.
"""
import collections
import glob
import os
import re
import subprocess
import sys


def plain(name):
    """Without <...> type arguments (a leading <Type> or <Type as Trait> is kept, plain)."""
    name = re.sub(r'\[[0-9a-f]{16}\]', '', name)
    out, depth, lead = [], 0, name.startswith('<')
    for i, ch in enumerate(name[1:] if lead else name):
        if ch == '<':
            depth += 1
        elif ch == '>' and not (out and out[-1] == '-'):
            if depth:
                depth -= 1
            elif lead:
                out.append('>')
                lead = False
        elif not depth:
            out.append(ch)
    s = ('<' if name.startswith('<') else '') + ''.join(out)
    s = re.sub(r'::::', '::', s)
    return re.sub(r'\{closure#\d+\}', '{closure}', s)


def from_map(path):
    rows = {}
    for line in open(path, encoding='utf-8', errors='replace'):
        m = re.match(r'\s*0001:([0-9a-f]{8})\s+(\S+)', line)
        if m:
            rows.setdefault(int(m[1], 16), m[2])
    at = sorted(rows)
    ndk = sorted(glob.glob(os.path.expandvars(r'%LOCALAPPDATA%\Android\Sdk\ndk\*\toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-cxxfilt.exe')))[-1]
    names = subprocess.run([ndk], input='\n'.join(rows[a] for a in at), capture_output=True, text=True, encoding='utf-8', errors='replace').stdout.splitlines()
    return [(at[i + 1] - at[i], names[i]) for i in range(len(at) - 1)]


def main():
    args = sys.argv[1:]
    if args[0] == '--lines':
        n = int(args[2]) if len(args) > 2 else 50
        got = []
        for line in open(args[1], encoding='utf-8', errors='replace'):
            m = re.match(r'\s*(\d+) \([^)]*\)\s+(\d+) \([^)]*\)\s+(.*)', line)
            if m and int(m[2]) > 1:
                got.append((int(m[1]), int(m[2]), m[3]))
        for lines, copies, name in sorted(got, reverse=True)[:n]:
            print(f'{lines:>8} lines {copies:>6} copies  {name[:150]}')
        return
    n = int(args[1]) if len(args) > 1 else 50
    total, copies, most = collections.Counter(), collections.Counter(), collections.Counter()
    for size, name in from_map(args[0]):
        p = plain(name)
        total[p] += size
        copies[p] += 1
        most[p] = max(most[p], size)
    rows = [(b, copies[p], p) for p, b in total.items() if copies[p] > 2]
    print(f'{sum(b for b, _, _ in rows):,} bytes in functions with more than 2 copies, of {sum(total.values()):,}')
    for b, c, p in sorted(rows, reverse=True)[:n]:
        print(f'{b:>8} B {c:>5} copies  max {most[p]:>5}  {p[:150]}')


if __name__ == '__main__':
    main()
