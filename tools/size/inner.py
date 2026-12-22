r"""Where a Windows exe's generated code goes, seen through inlining.

  python tools/size/inner.py <exe> <file.map> [--fn] [--in <generated fn re>] [--callee] [--n 60]

A sample every 33 bytes of the app crate's functions is asked of llvm-symbolizer with its inline frames
(an exe built with -Cdebuginfo=1, its .pdb beside it), and put on the innermost frame that lies
in rdilc's output (.../out/*.rs): the line rdilc wrote, whatever was inlined into or around it.

  --fn       sum by generated function (bind_sync, geo_moved, ...), wherever it was inlined
  (default)  sum by the line's shape: its text with names and numbers rubbed out
  --in <re>  only lines of generated functions matching
  --callee   with the shapes: the innermost function inlined there

The answers are kept beside the exe (<exe>.inner.txt) and read again while the exe is older.
"""
import collections
import concurrent.futures
import os
import re
import subprocess
import sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import shapes

SYM = os.environ.get('LLVM_SYMBOLIZER') or r'C:\Program Files\Microsoft Visual Studio\18\Community\VC\Tools\Llvm\x64\bin\llvm-symbolizer.exe'
STEP = 33  # a sample each so many bytes (the symbolizer takes ~10 ms an address)
JOBS = 12


def opt(name, default=None):
    return sys.argv[sys.argv.index(name) + 1] if name in sys.argv else default


def ask(exe, mapfile):
    kept = exe + '.inner.txt'
    if os.path.exists(kept) and os.path.getmtime(kept) > os.path.getmtime(exe):
        return open(kept, encoding='utf-8').read()
    crate = opt('--crate', 'blank')
    seen, addrs = set(), []
    for at, size, name in shapes.map_functions(mapfile):
        if at in seen or not re.search(rf'\b{crate}::', name):
            continue
        seen.add(at)
        addrs += range(at, at + size, STEP)
    def one(part):
        asked = '\n'.join(hex(0x140001000 + a) for a in part)
        return subprocess.run([SYM, '--inlines', '--output-style=LLVM', f'--obj={exe}'], input=asked,
                              capture_output=True, text=True, errors='replace').stdout.strip()
    size = len(addrs) // (JOBS * 4) + 1
    with concurrent.futures.ThreadPoolExecutor(JOBS) as pool:
        out = '\n\n'.join(pool.map(one, [addrs[i:i + size] for i in range(0, len(addrs), size)]))
    # one answer a line, its frames innermost first: "fn|file:line" joined by tabs
    rows = collections.Counter()
    for block in out.strip().split('\n\n'):
        ls = block.split('\n')
        rows['\t'.join(f'{f}|{w.rsplit(":", 1)[0]}' for f, w in zip(ls[::2], ls[1::2]))] += STEP
    text = '\n'.join(f'{n}\t{r}' for r, n in rows.items())
    open(kept, 'w', encoding='utf-8').write(text)
    return text


def rub(t):
    t = re.sub(r'"(?:[^"\\]|\\.)*"', '""', t.strip())
    t = re.sub(r'\b\w+_g::\w+', 'G', t)
    t = re.sub(r'\b(self|this|r|k|up|from)\.(?!dirty|st\b|tree|read|update|try_update)\w+', r'\1.F', t)
    t = re.sub(r'\b[A-Z][A-Za-z0-9_]*::', 'T::', t)
    t = re.sub(r'\bn\d*_?\w*_(root|wake|owner)\b|\bn\d+\b|\bn_\w+', 'N', t)
    t = re.sub(r'T::\w+_version', 'T::V_version', t)
    return re.sub(r'\b\d[\w.]*', '#', t)[:150]


def main():
    text = ask(sys.argv[1], sys.argv[2])
    only = re.compile(opt('--in', '.'))
    n, files = int(opt('--n', '60')), {}
    by, sites, total = collections.Counter(), collections.defaultdict(set), 0
    for row in text.split('\n'):
        size, *frames = row.split('\t')
        size = int(size)
        total += size
        hit = next((f for f in frames if re.search(r'[\\/]out[\\/]\w+\.rs:', f)), None)
        if not hit and '--in' in sys.argv:
            continue
        if not hit:
            by['(no generated frame) ' + re.sub(r'<.*', '', frames[-1].split('|')[0])[:70] if frames else '?'] += size
            continue
        fn, where = hit.rsplit('|', 1)
        fn = re.sub(r'<.*?>', '', fn)
        parts = [p for p in fn.split('::') if p and not p.startswith('closure')]
        name = re.sub(r'\d+', 'N', parts[-1]) if parts else fn
        if not only.search(name):
            continue
        if '--fn' in sys.argv:
            key = name
        else:
            file, _, line = where.rpartition(':')
            if file not in files:
                try:
                    files[file] = open(file, encoding='utf-8', errors='replace').read().split('\n')
                except OSError:
                    files[file] = []
            src = files[file]
            key = rub(src[int(line) - 1]) if 0 < int(line) <= len(src) else '(no line)'
            if '--callee' in sys.argv:
                key += '   <- ' + re.sub(r'<.*?>', '', frames[0].split('|')[0])[-50:]
        by[key] += size
        sites[key].add(where)
    print(f'{total:,} bytes looked at; {sum(by.values()):,} kept')
    for k, v in by.most_common(n):
        s = len(sites[k])
        print(f'{v:>8,} {s:>6} {v / max(s, 1):>7.0f}  {k}')


if __name__ == '__main__':
    main()
