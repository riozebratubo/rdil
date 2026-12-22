"""A Windows exe's code by crate, from the linker's map (link.exe /MAP).

  python tools/size/winmap.py <file.map> [crate] [n]

Build with the map (a RUSTFLAGS change rebuilds target\\small; the next plain build rebuilds it
back):
  $env:RUSTFLAGS = "-Clink-arg=/MAP:<path>.map"; .\\build.ps1 -Project <app> -Platform windows -LocalRdil -OutDir target\\size-out-map

A function's size is the gap to the next symbol in .text (section 0001), so padding goes to
the function before it. Rust's v0 names carry the crate (`Cs<hash>_<len><name>`); a name that is
not Rust's goes under its object file's library. With [crate], that crate's largest functions.
"""
import collections
import re
import sys


def crate_of(name, obj):
    m = re.search(r'C[sR]?\w*?_(\d+)([A-Za-z_]\w*)', name) if name.startswith('_R') else None
    if m:
        n = int(m[1])
        return m[2][:n]
    lib = obj.split(':')[0] if ':' in obj else obj
    return 'C/' + lib.replace('.lib', '').replace('.obj', '')[:30]


def main():
    path = sys.argv[1]
    only = sys.argv[2] if len(sys.argv) > 2 else None
    top = int(sys.argv[3]) if len(sys.argv) > 3 else 40
    rows = []
    for line in open(path, encoding='utf-8', errors='replace'):
        m = re.match(r'\s*0001:([0-9a-f]{8})\s+(\S+)\s+[0-9a-f]+\s+(?:f\s+)?(?:i\s+)?(\S+)?', line)
        if m:
            rows.append((int(m[1], 16), m[2], m[3] or ''))
    rows.sort()
    by_crate, funcs = collections.Counter(), []
    for i, (at, name, obj) in enumerate(rows):
        size = (rows[i + 1][0] - at) if i + 1 < len(rows) else 0
        c = crate_of(name, obj)
        by_crate[c] += size
        if only and c == only:
            funcs.append((size, name))
    total = sum(by_crate.values())
    print(f'{total:,} bytes of .text in {len(rows):,} symbols')
    if only:
        for size, name in sorted(funcs, reverse=True)[:top]:
            print(f'{size:>9,}  {name[:150]}')
        return
    for c, n in by_crate.most_common(top):
        print(f'{n:>9,} {100 * n / total:5.1f}%  {c}')


if __name__ == '__main__':
    main()
