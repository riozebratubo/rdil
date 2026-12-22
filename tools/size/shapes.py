r"""Generated code's bytes by the shape of the site that wrote them, rdil and DIL side by side.

  python tools/size/shapes.py <lib.so | exe> <function re> [--dil] [--map <file.map>] [--lines <shape>] [--top n]

Every instruction of the matching functions is put on the outermost source line it came from
(llvm-symbolizer over the line tables: rdil's release-sym profile from tools/size/profile.ps1,
or DIL's unstripped build/arm64-v8a-<app>/libmain.so, which has full DWARF). Each line's text
is sorted into a shape (a property handed to a child, a store into a node's field, ...), and
the shapes are summed: sites (distinct lines), bytes, bytes a site.

  --dil            the line patterns for dilc's C++ (default: rdilc's Rust)
  --map <file>     a Windows exe: its functions from link.exe's /MAP (a function's size is the
                   gap to the next symbol), its lines from the PDB beside it (<exe>.pdb, read by
                   llvm-pdbutil: $env:PDBUTIL, or DIL's dil/third_party/lldb/bin). Build it with
                   RUSTFLAGS="-Cdebuginfo=line-tables-only -Clink-arg=/DEBUG -Clink-arg=/OPT:REF
                   -Clink-arg=/OPT:ICF -Clink-arg=/MAP:<file>" (the exe's bytes stay the shipped
                   ones); the exe is target\small\x86_64-pc-windows-msvc\release\<app>.exe.
  --lines <shape>  print that shape's lines, largest first (to check the patterns)
  --top n          how many lines --lines prints (default 40)

Examples (2026-12-13, an app):
  python tools/size/shapes.py an app's files "^<main::\\w+::\\w+>::(flush|flush_level|rep\\d+_flush)$"
  python tools/size/shapes.py an app's files "^ui::\\w+(::Rep\\d+)?::(flush|dil_flush_)\\(" --dil
  python tools/size/shapes.py an app's files "^an app's files::(flush|flush_level|rep\\d+_flush)$" --map pop.map
"""
import collections
import os
import re
import subprocess
import sys

BIN = os.environ.get('NDK_BIN') or os.path.expandvars(
    r'%LOCALAPPDATA%\Android\Sdk\ndk\27.0.12077973\toolchains\llvm\prebuilt\windows-x86_64\bin')

# (shape, rdilc's Rust, dilc's C++): the first that matches a line wins
SHAPES = [
    ('dirty test', r'^if self\.dirty\.test\(', r'^if \(dirty_\.test\('),
    ('dispatch (match/switch)', r'^match level|^\d+ =>|^_ =>', r'^switch \(level\)|^case \d+:'),
    ('child setter (component)', r'\.update_dyn\(|\.update\(cx, ', r'^\s*\w+_\.set_\w+\((?!.*set_changed)'),
    ('node field, changed?', r'set_changed\(&mut cx\.tree', r'dil::set_changed\(\w+_\.'),
    ('relayout / repaint', r'cx\.tree\.(relayout|repaint|re\w+)\(', r'^dil::(relayout|repaint|re\w+)\('),
    ('own default (_given)', r'_given \{', r'_given_\)'),
    ('repeat resize', r'rep\d+_resize', r'dil_rep\d+_resize_'),
    ('revision bump', r'rev_\w+ \+= ', r'\+\+dil_rev_'),
    ('layout dirty / guard', r'layout_dirty|intersects', r'layout_dirty_|intersects'),
    ('let dil_v (value only)', r'^let dil_v = ', r'^$x'),
]


def msvc_name(n):
    """`?name@Class@ns@@...` as `ns::Class::name(...)`: the qualified name, enough to match on
    (no MSVC demangler is at hand; templates and operators other than ctor/dtor stay raw)."""
    m = re.match(r'\?(\?[01])?([^@?$][^@]*)((?:@[^@?$]+)*)@@', n)
    if not m:
        return n
    scope = [x for x in m[3].split('@') if x][::-1]
    if m[1] in ('?0', '?1'):
        # a constructor / destructor: the first part is the class itself
        return '::'.join(scope + [m[2], ('~' if m[1] == '?1' else '') + m[2]]) + '(...)'
    return '::'.join(scope + [m[2]]) + '(...)'


def map_functions(path):
    """(offset in .text, size, name) of each symbol in .text (section 0001) of a /MAP file
    (link.exe's or lld-link's). Symbols folded onto one address (ICF) each get the size up to
    the next address. Rust names are demangled by llvm-cxxfilt, MSVC ones by msvc_name."""
    rows = []
    for line in open(path, encoding='utf-8', errors='replace'):
        m = re.match(r'\s*0001:([0-9a-f]{8})\s+(\S+)\s+[0-9a-f]{16}\s', line)
        if m:
            rows.append((int(m[1], 16), m[2]))
    rows.sort()
    names = subprocess.run([os.path.join(BIN, 'llvm-cxxfilt')], input='\n'.join(n for _, n in rows), capture_output=True, text=True, errors='replace').stdout.split('\n')
    addrs = sorted({at for at, _ in rows})
    import bisect
    out = []
    for i, (at, n) in enumerate(rows):
        j = bisect.bisect_right(addrs, at)
        size = (addrs[j] - at) if j < len(addrs) else 0
        name = msvc_name(n) if n.startswith('?') else (names[i] if i < len(names) else n)
        out.append((at, size, name))
    return out


def pdb_lines(pdb, funcs):
    """Bytes by 'file:line' over the functions' ranges, from the PDB's line tables (CodeView puts
    inlined code on its call site's line: the outermost line, as the symbolizer's last frame)."""
    here = os.path.dirname(os.path.abspath(__file__))
    tool = os.environ.get('PDBUTIL') or os.path.join(here, '..', '..', '..', 'dil', 'third_party', 'lldb', 'bin', 'llvm-pdbutil.exe')
    dump = subprocess.run([tool, 'dump', '-l', pdb], capture_output=True, text=True, errors='replace').stdout
    import bisect
    starts = sorted((at, at + size) for at, size, _ in funcs)
    first = [a for a, _ in starts]

    def inside(at):
        """The end of the function holding `at`, or None."""
        i = bisect.bisect_right(first, at) - 1
        return starts[i][1] if i >= 0 and at < starts[i][1] else None
    out, file, end, pts = collections.Counter(), '', 0, []

    def flush_range():
        pts.sort()
        for i, (at, ln) in enumerate(pts):
            stop = inside(at)
            if stop is None:
                continue
            nxt = pts[i + 1][0] if i + 1 < len(pts) else end
            out[f'{file}:{ln}'] += max(0, min(nxt, end, stop) - at)
        pts.clear()
    for line in dump.splitlines():
        m = re.match(r'\s+0001:([0-9A-F]{8})-([0-9A-F]{8}),', line)
        if m or (line and not line.startswith(' ')):
            flush_range()
        if line and not line.startswith(' '):
            file = re.sub(r' \((SHA-256|MD5|SHA1|None|no checksum).*$', '', line.strip())
            continue
        if m:
            end = int(m[2], 16)
            continue
        pts.extend((int(a, 16), int(l)) for l, a in re.findall(r'(\d+) ([0-9A-F]{8}) !', line))
    flush_range()
    return out


def main():
    args = sys.argv[1:]
    dil = '--dil' in args
    show = args[args.index('--lines') + 1] if '--lines' in args else None
    top = int(args[args.index('--top') + 1]) if '--top' in args else 40
    lib, pattern = args[0], re.compile(args[1])
    funcs = []
    if '--map' in args:
        funcs = [f for f in map_functions(args[args.index('--map') + 1]) if pattern.search(f[2])]
    else:
        nm = subprocess.run([os.path.join(BIN, 'llvm-nm'), '-S', '-C', '--defined-only', lib], capture_output=True, text=True, errors='replace').stdout
        for line in nm.splitlines():
            m = re.match(r'([0-9a-f]+) ([0-9a-f]+) [tT] (.*)', line)
            if m and pattern.search(m[3]):
                funcs.append((int(m[1], 16), int(m[2], 16), m[3]))
    total = sum(s for _, s, _ in funcs)
    print(f'{len(funcs)} functions, {total:,} bytes')
    files, per_line = {}, collections.Counter()
    if '--map' in args:
        per_line = pdb_lines(os.path.splitext(lib)[0] + '.pdb', funcs)
    else:
        asked = '\n'.join(hex(a) for at, s, _ in funcs for a in range(at, at + s, 4))
        out = subprocess.run([os.path.join(BIN, 'llvm-symbolizer'), '-C', '--inlines', '--output-style=LLVM', f'--obj={lib}'], input=asked, capture_output=True, text=True, errors='replace').stdout
        for block in out.strip().split('\n\n'):
            where = block.split('\n')[-1].rsplit(':', 1)[0]
            per_line[where] += 4
    shapes, sites, lines_of = collections.Counter(), collections.Counter(), collections.defaultdict(list)
    for where, n in per_line.items():
        file, _, line = where.rpartition(':')
        if file not in files:
            try:
                files[file] = open(file, encoding='utf-8', errors='replace').read().split('\n')
            except OSError:
                files[file] = []
        try:
            text = files[file][int(line) - 1].strip() if int(line) > 0 else ''
        except (ValueError, IndexError):
            text = ''
        shape = 'no line (0) / prologue' if not text else 'other'
        for name, rs, cs in SHAPES:
            if text and re.search(cs if dil else rs, text):
                shape = name
                break
        shapes[shape] += n
        sites[shape] += 1
        lines_of[shape].append((n, text))
    for name, n in shapes.most_common():
        print(f'{n:>9,} {100 * n / max(total, 1):5.1f}%  {sites[name]:>6} lines  {n / sites[name]:7.1f} B/line  {name}')
    if show:
        for n, text in sorted(lines_of[show], key=lambda r: -r[0])[:top]:
            print(f'{n:>7}  {text[:170]}')


if __name__ == '__main__':
    main()
