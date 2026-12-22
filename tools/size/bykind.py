r"""A Windows exe's generated code by the method's name, summed over every component.

  python tools/size/bykind.py <file.map> <regex on the demangled name> [n] [--split]

--split: one row per (component, method). Names come from shapes.map_functions, so rdil's and
DIL's maps both read.  rdil: "^<?an app::"   DIL: "^ui::"
"""
import collections
import re
import sys
sys.path.insert(0, __import__('os').path.dirname(__file__))
import shapes

args = [a for a in sys.argv[1:] if not a.startswith('--')]
want, n = re.compile(args[1]), int(args[2]) if len(args) > 2 else 40
split = '--split' in sys.argv
by, cnt, seen = collections.Counter(), collections.Counter(), set()
total = 0
for at, size, name in shapes.map_functions(args[0]):
    if at in seen or not want.search(name):
        continue
    seen.add(at)
    total += size
    clean = re.sub(r'::<.*', '', name) if not name.startswith('<') else re.sub(r'^<([^<>]*(?:<[^<>]*>)?[^<>]*?)(?: as ([\w:]+))?.*?>::', lambda m: (m[2] or m[1]) + '::', name)
    clean = clean.split('(')[0]
    parts = [p for p in clean.split('::') if p]
    clos = '{closure' in name
    meth = next((p for p in reversed(parts) if not p.startswith('{') and not p.startswith('<')), name)
    meth = re.sub(r'\d+', 'N', meth) if not split else meth
    key = (('::'.join(parts[:-1])[-50:] + '::') if split else '') + meth + (' {closure}' if clos else '')
    by[key] += size
    cnt[key] += 1
print(f'{total:,} bytes')
for k, v in by.most_common(n):
    print(f'{v:>9,} {cnt[k]:>5}  {k}')
