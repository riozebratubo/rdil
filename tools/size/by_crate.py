"""Where a libmain.so's bytes go: symbol sizes added up by crate and by module.

  python tools/size/by_crate.py <llvm-nm> <unstripped library> [modules|symbols|<crate>]
"""
import re, subprocess, sys
from collections import Counter

nm, lib = sys.argv[1:3]
how = sys.argv[3] if len(sys.argv) > 3 else 'crates'
out = subprocess.run([nm, '-S', '-C', '--size-sort', lib], capture_output=True, text=True, errors='replace').stdout
crates, mods, syms = Counter(), Counter(), []
for line in out.splitlines():
    m = re.match(r'[0-9a-f]+ ([0-9a-f]+) (\w) (.*)', line)
    if not m or m[2] in 'bB':
        continue
    n, name = int(m[1], 16), m[3]
    p = re.search(r'([A-Za-z_]\w*)(?:\[[0-9a-f]+\])?::(\w+)', name.lstrip('<&'))
    c = p[1] if p else '(C or data)'
    crates[c] += n
    mods[f'{c}::{p[2]}' if p else name[:60]] += n
    syms.append((n, m[2], name))
total = sum(crates.values())
print(f'{total:,} bytes in symbols')
if how == 'crates': rows = crates.most_common(25)
elif how == 'modules': rows = mods.most_common(60)
elif how == 'symbols': rows = [(f'{t} {s[:170]}', n) for n, t, s in sorted(syms, reverse=True)[:60]]
else: rows = [(k, v) for k, v in mods.most_common() if k.startswith(how)][:50]
for k, v in rows:
    print(f'{v:>9,} {100 * v / total:5.1f}%  {k}')
