"""Where a Mac binary's code goes (by_crate.py's sibling for Mach-O): each function's bytes are
the distance to the next symbol in __TEXT,__text (Mach-O symbols carry no sizes), names
demangled by c++filt, added up by crate, module or function.

  python3 -I tools/size/macho.py <unstripped binary> [crates|modules|symbols|<prefix>] [n]
  python3 -I tools/size/macho.py <a> diff <b> [n]        modules there minus here
  python3 -I tools/size/macho.py <a> lines <fn regex> [n]  one function's bytes by source line
                                                          (a profile built with --lines)

Build it with tools/size/profile.sh (ld64's deduplication off, so a byte stays where it came
from).
"""
import collections
import re
import subprocess
import sys


def text_symbols(path):
    out = subprocess.run(['nm', '-n', '-m', '--defined-only', path], capture_output=True, text=True, errors='replace').stdout
    rows = []
    for line in out.splitlines():
        m = re.match(r'([0-9a-f]+) \((__TEXT,__text)\) \S+ \S+ (?:\[[^\]]*\] )?(\S.*)', line) or re.match(r'([0-9a-f]+) \((__TEXT,__text)\) (?:\S+ )*?(_\S+)$', line)
        if m:
            rows.append((int(m[1], 16), m[3].split(' ')[-1]))
    # the section's end
    sec = subprocess.run(['otool', '-l', path], capture_output=True, text=True).stdout
    end = None
    for block in sec.split('Section')[1:]:
        if 'sectname __text' in block and 'segname __TEXT' in block:
            addr = int(re.search(r'addr (0x[0-9a-f]+)', block)[1], 16)
            size = int(re.search(r'size (0x[0-9a-f]+)', block)[1], 16)
            end = addr + size
    rows.sort()
    names = [n for _, n in rows]
    dem = subprocess.run(['c++filt', '-_'], input='\n'.join(names), capture_output=True, text=True, errors='replace').stdout.splitlines()
    if len(dem) != len(names):
        dem = names
    syms = []
    for i, (at, _) in enumerate(rows):
        nxt = rows[i + 1][0] if i + 1 < len(rows) else (end or at)
        size = nxt - at
        if size > 0:
            name = re.sub(r'::h[0-9a-f]{16}$', '', dem[i])
            syms.append((size, name))
    return syms


def crate_of(name):
    n = name.lstrip('<&* ')
    n = re.sub(r'^(dyn |impl |mut |const )', '', n)
    p = re.match(r'([A-Za-z_]\w*)(?:\[[0-9a-f]+\])?::(\w+)', n)
    if p:
        return p[1], f'{p[1]}::{p[2]}'
    return '(C or other)', name[:70]


def tally(syms):
    crates, mods = collections.Counter(), collections.Counter()
    for size, name in syms:
        c, m = crate_of(name)
        crates[c] += size
        mods[m] += size
    return crates, mods


def lines(path, pattern, n):
    out = subprocess.run(['nm', '-n', '-m', '--defined-only', path], capture_output=True, text=True, errors='replace').stdout
    rows = []
    for line in out.splitlines():
        m = re.match(r'([0-9a-f]+) \(__TEXT,__text\) .* (_\S+)$', line)
        if m:
            rows.append((int(m[1], 16), m[2]))
    rows.sort()
    dem = subprocess.run(['c++filt', '-_'], input='\n'.join(r[1] for r in rows), capture_output=True, text=True).stdout.splitlines()
    tool = subprocess.run(['xcrun', '--find', 'llvm-objdump'], capture_output=True, text=True).stdout.strip()
    per, files, total, count = collections.Counter(), collections.Counter(), 0, 0
    for i, (at, _) in enumerate(rows):
        if not re.search(pattern, dem[i]) or i + 1 >= len(rows):
            continue
        end = rows[i + 1][0]
        total += end - at
        count += 1
        asm = subprocess.run([tool, '-d', '-l', '--no-show-raw-insn', f'--dsym={path}.dSYM', f'--start-address={at:#x}', f'--stop-address={end:#x}', path], capture_output=True, text=True, errors='replace').stdout
        where, last = '?', None
        for l in asm.splitlines():
            m = re.match(r'; (/\S+):(\d+)', l)
            if m:
                where = f"{m[1].split('/rust/')[-1].split('/library/')[-1]}:{m[2]}"
                where = re.sub(r'^target/.*/out/', 'out/', where)
                continue
            m = re.match(r'\s*([0-9a-f]+):', l)
            if m:
                a = int(m[1], 16)
                if last is not None:
                    per[last[1]] += a - last[0]
                last = (a, where)
        if last is not None:
            per[last[1]] += end - last[0]
    print(f'{total:,} bytes in {count} function(s) matching {pattern}')
    for k, v in per.items():
        files[k.rsplit(':', 1)[0]] += v
    print('  by file:')
    for k, v in files.most_common(20):
        print(f'  {v:>8,}  {k}')
    print('  by line:')
    for k, v in per.most_common(n):
        print(f'  {v:>8,}  {k}')


def main():
    path = sys.argv[1]
    how = sys.argv[2] if len(sys.argv) > 2 else 'crates'
    if how == 'lines':
        lines(path, sys.argv[3], int(sys.argv[4]) if len(sys.argv) > 4 else 30)
        return
    syms = text_symbols(path)
    crates, mods = tally(syms)
    total = sum(s for s, _ in syms)
    if how == 'diff':
        other = text_symbols(sys.argv[3])
        n = int(sys.argv[4]) if len(sys.argv) > 4 else 40
        _, mods2 = tally(other)
        t2 = sum(s for s, _ in other)
        print(f'{total:,} -> {t2:,} ({t2 - total:+,})')
        keys = set(mods) | set(mods2)
        for k in sorted(keys, key=lambda k: -abs(mods2[k] - mods[k]))[:n]:
            if mods2[k] != mods[k]:
                print(f'{mods2[k] - mods[k]:>+9,}  {mods[k]:>9,} -> {mods2[k]:>9,}  {k}')
        return
    n = int(sys.argv[3]) if len(sys.argv) > 3 else 40
    print(f'{total:,} bytes of code')
    if how == 'crates':
        rows = crates.most_common(n)
    elif how == 'modules':
        rows = mods.most_common(n)
    elif how == 'symbols':
        rows = [(name[:150], s) for s, name in sorted(syms, reverse=True)[:n]]
    else:
        rows = [(name[:150], s) for s, name in sorted(syms, reverse=True) if crate_of(name)[1].startswith(how) or name.startswith(how)][:n]
    for k, v in rows:
        print(f'{v:>9,} {100 * v / total:5.1f}%  {k}')


main()
