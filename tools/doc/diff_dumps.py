"""Compares DIL's doc_dump (<html>.dil.txt) with rdil's (<html>.rdil.txt) over a list.

    python tools/doc/diff_dumps.py build/d5/books/all.txt [--show N]

Exact text comparison: the two engines should agree to the hundredth."""
import sys
lst = sys.argv[1]
show = int(sys.argv[sys.argv.index('--show') + 1]) if '--show' in sys.argv else 10
same = diff = missing = 0
shown = 0
for path in open(lst, encoding='utf-8', errors='replace').read().split('\n'):
    path = path.strip()
    if not path:
        continue
    try:
        a = open(path + '.dil.txt', encoding='utf-8').read().split('\n')
        b = open(path + '.rdil.txt', encoding='utf-8').read().split('\n')
    except OSError:
        missing += 1
        continue
    if a == b:
        same += 1
        continue
    diff += 1
    if shown < show:
        shown += 1
        for i in range(max(len(a), len(b))):
            x = a[i] if i < len(a) else '<none>'
            y = b[i] if i < len(b) else '<none>'
            if x != y:
                print(f'{path}:{i + 1}\n  dil : {x}\n  rdil: {y}')
                break
print(f'same {same}, differ {diff}, missing {missing}')
