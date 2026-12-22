"""The generated code's bytes by what it is for: flush, create, the walks, the setters' masks.

  python tools/size/generated.py <llvm-nm> <profile library> [component]
"""
import collections
import re
import subprocess
import sys

c, k, comps = collections.Counter(), collections.Counter(), collections.Counter()
only = sys.argv[3] if len(sys.argv) > 3 else None
for line in subprocess.run([sys.argv[1], '-S', '-C', '--defined-only', sys.argv[2]], capture_output=True, text=True, errors='replace').stdout.splitlines():
    m = re.match(r'[0-9a-f]+ ([0-9a-f]+) (\w) (.*)', line)
    if not m or m[2] in 'bB' or 'main::' not in m[3]:
        continue
    n, s = int(m[1], 16), re.sub(r'\{closure#\d+\}', '{c}', m[3])
    comp = re.search(r'main::(\w+)::', s)
    if only and (not comp or comp[1] != only):
        continue
    comps[comp[1] if comp else '?'] += n
    if 'entity::Handle' in s or 'entity::' in s:
        w = re.search(r'entity::(\w+)(?:<.*?>+::(\w+))?', s)
        key = 'entity ' + (w[2] or w[1])
    elif 'drop_glue' in s:
        key = 'drop_glue'
    else:
        w = re.search(r'>::([a-z]\w*)(?:::<.*)?((?:::\{c\})*)$', s) or re.search(r'::([a-z]\w*)((?:::\{c\})*)$', s)
        key = (w[1] + w[2]) if w else s[:60]
        if re.match(r'h\d+', key):
            key = 'handlers h<N>'
        elif re.match(r'fn_', key):
            key = 'fn_* (functions)'
        elif re.match(r'(refresh_|.*_version$)', key):
            key = 'theme refresh/version'
        elif re.match(r'set_', key):
            key = 'set_*'
        elif re.match(r'rep\d+_', key):
            key = re.sub(r'rep\d+', 'rep<N>', key)
    c[key] += n
    k[key] += 1
print(f'{sum(c.values()):,}')
for a, b in c.most_common(44):
    print(f'{b:>8,} {k[a]:>5}  {a}')
if not only:
    print()
    for a, b in comps.most_common(20):
        print(f'{b:>8,}  {a}')
