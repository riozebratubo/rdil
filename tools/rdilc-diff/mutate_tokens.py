# Damaged copies of the repo's files of one kind (.req, .qry, ...), for parse_diff.py: a
# token dropped, doubled, or swapped for another token seen in the same kind of file, with
# a fixed seed, so both compilers meet the same broken files every run. Each copy keeps its
# original's extension and sits in <out dir>.
#   python mutate_tokens.py <ext> <out dir> [copies per file]
#   then: python parse_diff.py --mode req <out dir>
import os
import random
import re
import subprocess
import sys

ext, out_dir = sys.argv[1], sys.argv[2]
per = int(sys.argv[3]) if len(sys.argv) > 3 else 20
repo = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
os.makedirs(out_dir, exist_ok=True)
for old in os.listdir(out_dir):
    os.remove(os.path.join(out_dir, old))

names = subprocess.run(['git', '-c', 'core.quotepath=off', 'ls-files', '-z', '*' + ext], cwd=repo,
                       capture_output=True, check=True).stdout.split(b'\0')
tok = re.compile(rb'"(?:[^"\\\n]|\\.)*"|[A-Za-z_][A-Za-z0-9_]*|[0-9][0-9A-Za-z_.]*|\S')
texts = []
for n in names:
    if not n:
        continue
    try:
        texts.append(open(os.path.join(repo, n.decode('utf-8')), 'rb').read())
    except OSError:
        pass
pool = sorted({m.group(0) for t in texts for m in tok.finditer(t)})
rng = random.Random(1206)
made = 0
for n, t in enumerate(texts):
    for k in range(per):
        b = t
        for _ in range(1 + k % 3):
            spans = [m.span() for m in tok.finditer(b)] or [(0, 0)]
            a, e = spans[rng.randrange(len(spans))]
            how = rng.randrange(3)
            if how == 0:
                b = b[:a] + b[e:]
            elif how == 1:
                b = b[:e] + b' ' + b[a:e] + b[e:]
            else:
                b = b[:a] + pool[rng.randrange(len(pool))] + b[e:]
        open(os.path.join(out_dir, f'{n:04d}_{k:02d}{ext}'), 'wb').write(b)
        made += 1
print(made, 'damaged copies of', len(texts), ext, 'files')
