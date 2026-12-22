# Damaged copies of the repo's pictures, for image-parity's -Fuzz pass: each source is
# cut short at a few places and has bytes flipped at a few more, with a fixed seed, so
# both decoders meet the same broken files every run.
#   python mutate.py <files.txt> <out dir> [copies per file]
import os
import random
import sys

src_list, out_dir = sys.argv[1], sys.argv[2]
per = int(sys.argv[3]) if len(sys.argv) > 3 else 12
rng = random.Random(1206)
os.makedirs(out_dir, exist_ok=True)
paths = [l.strip().lstrip('﻿') for l in open(src_list, encoding='utf-8') if l.strip()]
# Every JPEG, GIF, WebP and HEIF there is, and one PNG in 20 (there are many).
picked = [p for p in paths if not p.lower().endswith('.png')] + [p for i, p in enumerate(sorted(p for p in paths if p.lower().endswith('.png'))) if i % 20 == 0]
made = []
for n, p in enumerate(picked):
    data = open(p, 'rb').read()
    if len(data) < 16:
        continue
    ext = os.path.splitext(p)[1].lower()
    for k in range(per):
        b = bytearray(data)
        if k % 3 == 0:
            b = b[: rng.randrange(8, len(b))]
        else:
            # Flips kept past the signature, so the file is still taken for what it was.
            for _ in range(1 + k % 5):
                at = rng.randrange(12, len(b)) if len(b) > 12 else 0
                b[at] = rng.randrange(256)
        name = os.path.join(out_dir, f'{n:04d}_{k:02d}{ext}')
        open(name, 'wb').write(b)
        made.append(name)
open(os.path.join(out_dir, 'list.txt'), 'w', encoding='utf-8').write('\n'.join(made) + '\n')
print(len(made), 'damaged copies of', len(picked), 'pictures')
