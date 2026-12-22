"""DIL's library by namespace, to set beside reach.py's modules: generated code, the
runtime, the C++ library.   python tools/size/dil_split.py <llvm-nm> <libmain.so>"""
import collections, re, subprocess, sys
c = collections.Counter(); one = collections.Counter(); total = 0
for line in subprocess.run([sys.argv[1], '-S', '-C', '--defined-only', sys.argv[2]], capture_output=True, text=True, errors='replace').stdout.splitlines():
    m = re.match(r'[0-9a-f]+ ([0-9a-f]+) (\w) (.*)', line)
    if not m or m[2] in 'bB':
        continue
    n, s = int(m[1], 16), m[3]
    total += n
    t = re.search(r'\bui::(\w+)', s)
    if t: g = 'generated (ui::)'; one[t[1]] += n
    elif re.search(r'std::__ndk1|__cxx|libunwind|_Unwind|operator (new|delete)|__cxa|unw_', s.split('<')[0]): g = 'C++ library'
    elif 'dil::' in s: g = 'dil'; one['dil::' + (re.search(r'dil::(?:\(anonymous namespace\)::)?(\w+)', s) or [0, '?'])[1]] += n
    elif s.startswith('stb') or 'stbtt' in s: g = 'stb'
    else: g = 'other'
    c[g] += n
print(f'{total:,}')
for k, v in c.most_common(): print(f'{v:>9,}  {k}')
print()
for k, v in one.most_common(40): print(f'{v:>9,}  {k}')
