# The shader texts for image-parity's -Glsl pass: every `fragment { ... }` and
# `vertex { ... }` block in the repo's .dil files, and every .frag / .vert, each written
# to <out dir> as its own file, listed in <out dir>/list.txt. With a copies count, damaged
# copies of each instead -- a token dropped, doubled, or swapped for another GLSL token --
# with a fixed seed, so both front ends meet the same broken shaders every run.
#   python shaders.py <repo> <out dir> [copies per shader]
import os
import random
import re
import subprocess
import sys

repo, out_dir = sys.argv[1], sys.argv[2]
per = int(sys.argv[3]) if len(sys.argv) > 3 else 0
os.makedirs(out_dir, exist_ok=True)

files = subprocess.run(['git', '-c', 'core.quotepath=off', 'ls-files', '-z', '*.dil', '*.frag', '*.vert'],
                       cwd=repo, capture_output=True, check=True).stdout.split(b'\0')
texts = []
opener = re.compile(rb'^[ \t]*(fragment|vertex)[ \t]*\{', re.M)
for f in files:
    if not f:
        continue
    p = os.path.join(repo, f.decode('utf-8'))
    try:
        data = open(p, 'rb').read()
    except OSError:
        continue
    if not p.endswith('.dil'):
        texts.append(data)
        continue
    for m in opener.finditer(data):
        i = m.end()
        depth = 1
        j = i
        while j < len(data) and depth:
            c = data[j:j + 1]
            if c == b'{':
                depth += 1
            elif c == b'}':
                depth -= 1
            j += 1
        texts.append(data[i:j - 1])

# Tokens to swap in: GLSL's words and operators, what the subset refuses as well as takes.
POOL = [b'float', b'int', b'uint', b'bool', b'vec2', b'vec3', b'vec4', b'ivec3', b'uvec2', b'bvec4',
        b'mat4', b'sampler2D', b'const', b'uniform', b'in', b'out', b'inout', b'if', b'else', b'for',
        b'while', b'do', b'return', b'break', b'continue', b'discard', b'main', b'texture', b'source',
        b'fColor', b'dil_TexCoord0', b'u0', b'u7', b'x', b'.xyzw', b'.rg', b'0', b'1', b'1.5', b'0x80000000',
        b'4294967295u', b'1e3', b'(', b')', b'{', b'}', b'[', b']', b';', b',', b'=', b'+=', b'/=', b'%=',
        b'<<=', b'+', b'-', b'*', b'/', b'%', b'<<', b'>>', b'&&', b'||', b'^^', b'!', b'~', b'?', b':',
        b'==', b'!=', b'<', b'>=', b'++', b'--', b'#define X 1\n', b'dil_x', b'atan', b'mod', b'modf',
        b'clamp', b'mix', b'dFdx', b'float(', b'vec3(', b'struct']
tok = re.compile(rb'[A-Za-z_][A-Za-z0-9_]*|[0-9][0-9A-Za-z_.]*|\S')
rng = random.Random(1206)
made = []
for n, t in enumerate(texts):
    if per == 0:
        name = os.path.join(out_dir, f'{n:04d}.glsl')
        open(name, 'wb').write(t)
        made.append(name)
        continue
    spans = [m.span() for m in tok.finditer(t)]
    if not spans:
        continue
    for k in range(per):
        b = t
        for _ in range(1 + k % 3):
            spans_b = [m.span() for m in tok.finditer(b)] or [(0, 0)]
            a, e = spans_b[rng.randrange(len(spans_b))]
            how = rng.randrange(3)
            if how == 0:
                b = b[:a] + b[e:]
            elif how == 1:
                b = b[:e] + b' ' + b[a:e] + b[e:]
            else:
                b = b[:a] + POOL[rng.randrange(len(POOL))] + b[e:]
        name = os.path.join(out_dir, f'{n:04d}_{k:02d}.glsl')
        open(name, 'wb').write(b)
        made.append(name)
open(os.path.join(out_dir, 'list.txt'), 'w', encoding='utf-8').write('\n'.join(made) + '\n')
print(len(made), 'shader texts from', len(texts), 'shaders')
