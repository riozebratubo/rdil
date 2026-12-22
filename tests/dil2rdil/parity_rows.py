"""FEATURE_PARITY.md's Samples rows from convert-samples.ps1's results.tsv: what dil2rdil
made of each DIL sample (converted, type-checked, stubs left). R18 finishes each by hand and
marks it done.

    python tests/dil2rdil/parity_rows.py [build/dil2rdil/results.tsv]
"""
import pathlib
import sys

rust = pathlib.Path(__file__).resolve().parents[2]
tsv = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else rust / 'build' / 'dil2rdil' / 'results.tsv'
last = {}
for line in tsv.read_text(encoding='utf-8-sig').splitlines():
    parts = line.split('\t')
    if len(parts) == 4:
        last[parts[0]] = parts
fp = rust / 'FEATURE_PARITY.md'
text = fp.read_text(encoding='utf-8')
out = []
in_samples = False
for line in text.splitlines():
    if line.startswith('## '):
        in_samples = line.strip() == '## Samples'
    if in_samples and line.startswith('| ') and not line.startswith('| sample') and not line.startswith('|---'):
        cells = [c.strip() for c in line.strip('|').split('|')]
        name = cells[0]
        if name in last and cells[2] in ('todo', 'partial'):
            _, natives, todo, check = last[name]
            if check == 'ok':
                what = f'dil2rdil: converted, type-checks; natives {natives or "0/0"} whole, {todo or 0} todo_cxx! (R18 finishes it)'
            else:
                what = f'dil2rdil: converted; rdilc cannot build it yet (see build/dil2rdil/{name}/check.log)'
            line = f'| {name} | {what} | partial |'
    out.append(line)
fp.write_text('\n'.join(out) + '\n', encoding='utf-8')
print(f'{len(last)} samples')
