"""Who calls a function in a Windows exe: link.exe's map beside dumpbin's disassembly.

  python tools/size/wincalls.py <exe> <file.map> <callee re> [n]

Lists the functions matching (bytes, direct calls and address-takings by `lea`), then the call
sites by crate and the n functions with the most. The map is winmap.py's (-Clink-arg=/MAP:).
Functions folded onto one address (ICF) are listed under every name they have.
"""
import bisect
import collections
import glob
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from winmap import crate_of


def main():
    exe, path, want = sys.argv[1], sys.argv[2], re.compile(sys.argv[3])
    top = int(sys.argv[4]) if len(sys.argv) > 4 else 25
    names = collections.defaultdict(list)
    for line in open(path, encoding='utf-8', errors='replace'):
        m = re.match(r'\s*0001:[0-9a-f]{8}\s+(\S+)\s+([0-9a-f]{16})\s+(?:f\s+)?(?:i\s+)?(\S+)?', line)
        if m:
            names[int(m[2], 16)].append((m[1], m[3] or ''))
    starts = sorted(names)
    targets = {a for a, ns in names.items() if any(want.search(n) for n, _ in ns)}
    dumpbin = sorted(glob.glob(r'C:\Program Files*\Microsoft Visual Studio\*\*\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe'))[-1]
    out = subprocess.run([dumpbin, '/nologo', '/disasm:nobytes', exe], capture_output=True, text=True, errors='replace').stdout
    calls, per_fn, per_crate = collections.Counter(), collections.Counter(), collections.Counter()
    for line in out.splitlines():
        m = re.match(r'\s*([0-9A-F]{16}):\s+(call|jmp|lea)\s.*?([0-9A-F]{16})h?\]?\s*$', line)
        if not m or int(m[3], 16) not in targets:
            continue
        to = int(m[3], 16)
        at = starts[bisect.bisect_right(starts, int(m[1], 16)) - 1]
        if at == to:
            continue
        calls[to] += 1
        name, obj = names[at][0]
        per_fn[name] += 1
        per_crate[crate_of(name, obj)] += 1
    for a in sorted(targets, key=lambda a: -calls[a])[:top]:
        i = bisect.bisect_right(starts, a)
        size = (starts[i] if i < len(starts) else a) - a
        print(f'{calls[a]:>6} calls {size:>6} B  {names[a][0][0][:130]}')
    print(f'--- {sum(calls.values())} sites, by crate')
    for c, n in per_crate.most_common(top):
        print(f'{n:>6}  {c}')
    print('--- by function')
    for f, n in per_fn.most_common(top):
        print(f'{n:>6}  {f[:150]}')


if __name__ == '__main__':
    main()
