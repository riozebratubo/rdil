"""What keeps each byte of a library linked: the reference graph of an unstripped arm64
libmain.so, read back from its code (calls, addresses taken) and its relocations.

  python tools/size/reach.py <lib.so> [command]

  modules [n]         bytes by crate::module, what is there (the default)
  retained [n] [re]   by function: the bytes that would go if nothing reached it (its
                      dominator subtree). The list to work down.
  why <re> [n]        the shortest chain of references from the app's entry to each match
  who <re>            what refers to the matches directly
  into <re>           the doors: each match that code outside the matches refers to, and from where
  cut <re>            the bytes that would go if every match were unreachable, by module
  only <re>           the bytes reached through the matches and nothing else, by function
  lines <re> [n]      one function's bytes by the line of its own source they came from
  inlined <re> [n]    ...and by what was inlined into it
  diff <other.so>     modules here against modules there

Build the library with tools/size/profile.ps1: the machine outliner and identical code
folding off, so that a byte stays in the function it came from. Sizes are then larger than
what ships; what they compare is right.
"""
import bisect
import collections
import os
import re
import subprocess
import sys

BIN = os.environ.get('NDK_BIN') or os.path.expandvars(
    r'%LOCALAPPDATA%\Android\Sdk\ndk\27.0.12077973\toolchains\llvm\prebuilt\windows-x86_64\bin')


def tool(name, *args):
    return subprocess.run([os.path.join(BIN, name), *args], capture_output=True, text=True, errors='replace').stdout


class Lib:
    def __init__(self, path):
        self.path = path
        self.names, self.size, self.kind, starts = {}, {}, {}, []
        for line in tool('llvm-nm', '-S', '-C', '--defined-only', path).splitlines():
            m = re.match(r'([0-9a-f]+) ([0-9a-f]+) (\w) (.*)', line)
            if not m or m[3] in 'bB':
                continue
            at, size = int(m[1], 16), int(m[2], 16)
            if size and (at not in self.size or size > self.size[at]):
                self.names[at], self.size[at], self.kind[at] = m[4], size, m[3]
        self.starts = sorted(self.size)
        self.refs = collections.defaultdict(set)
        self.raw = []  # (function, address it names): placed once the unnamed data is known
        self.code()
        relocs = self.relocs()
        self.unnamed([t for _, t in self.raw] + [t for _, t in relocs])
        for a, at in self.raw:
            self.link(a, at)
        for at, to in relocs:
            src = self.find(at)
            if src is not None:
                self.link(src, to)
        exported = set()
        for line in tool('llvm-nm', '-D', '--defined-only', path).splitlines():
            m = re.match(r'([0-9a-f]+) \w ', line)
            if m:
                exported.add(int(m[1], 16))
        self.roots = {a for a in (self.find(x) for x in exported) if a is not None}

    def find(self, at):
        i = bisect.bisect_right(self.starts, at) - 1
        if i < 0:
            return None
        s = self.starts[i]
        return s if at < s + self.size[s] else None

    def code(self):
        here, pages = None, {}
        for line in tool('llvm-objdump', '-d', '--no-show-raw-insn', '--no-print-imm-hex', self.path).splitlines():
            m = re.match(r'\s*([0-9a-f]+):\s+(\S+)\s*(.*)', line)
            if not m:
                pages = {}
                continue
            at, op, args = int(m[1], 16), m[2], m[3]
            if here is None or not here <= at < here + self.size[here]:
                here = self.find(at)
                pages = {}
            if here is None:
                continue
            if op in ('bl', 'b') or op.startswith('b.') or op in ('cbz', 'cbnz', 'tbz', 'tbnz'):
                t = re.search(r'0x([0-9a-f]+)', args)
                if t:
                    self.raw.append((here, int(t[1], 16)))
            elif op == 'adrp':
                t = re.match(r'(\w+), 0x([0-9a-f]+)', args)
                if t:
                    pages[t[1]] = int(t[2], 16)
            elif op == 'adr':
                t = re.search(r'0x([0-9a-f]+)', args)
                if t:
                    self.raw.append((here, int(t[1], 16)))
            elif op == 'add':
                t = re.match(r'(\w+), (\w+), #(\d+)$', args)
                if t and t[2] in pages:
                    self.raw.append((here, pages[t[2]] + int(t[3])))
            elif op.startswith('ld') or op.startswith('st'):
                t = re.search(r'\[(\w+)(?:, #(\d+))?\]', args)
                if t and t[1] in pages:
                    self.raw.append((here, pages[t[1]] + int(t[2] or 0)))

    def relocs(self):
        out = []
        for line in tool('llvm-readelf', '-rW', self.path).splitlines():
            m = re.match(r'([0-9a-f]{16})\s+\S+\s+R_AARCH64_(RELATIVE|ABS64|GLOB_DAT)\s+(.*)', line)
            # (a symbol's line reads "<value> <name> + <addend>", a relative one the addend alone)
            t = m and re.match(r'([0-9a-f]+)', m[3])
            if t:
                out.append((int(m[1], 16), int(t[1], 16)))
        return out

    def unnamed(self, targets):
        """Constants and vtables have no symbols: each starts where something points, and
        runs to the next one."""
        data = []
        for line in tool('llvm-readelf', '-SW', self.path).splitlines():
            m = re.match(r'\s*\[\s*\d+\]\s+(\.rodata\S*|\.data\S*)\s+\S+\s+([0-9a-f]+)\s+[0-9a-f]+\s+([0-9a-f]+)', line)
            if m:
                data.append((int(m[2], 16), int(m[2], 16) + int(m[3], 16), m[1]))
        for lo, hi, name in data:
            new = sorted({t for t in targets if lo <= t < hi and self.find(t) is None})
            edges = sorted(new + [a for a in self.starts if lo <= a < hi] + [hi])
            for t in new:
                self.names[t] = f'({name} {t:x})'
                self.size[t] = edges[bisect.bisect_right(edges, t)] - t
                self.kind[t] = 'r'
        self.starts = sorted(self.size)

    def link(self, a, at):
        b = self.find(at)
        if b is not None and b != a:
            self.refs[a].add(b)

    def reached(self, without=()):
        seen, todo = set(), [r for r in self.roots if r not in without]
        while todo:
            a = todo.pop()
            if a in seen:
                continue
            seen.add(a)
            todo.extend(b for b in self.refs.get(a, ()) if b not in seen and b not in without)
        return seen

    def module(self, a):
        n = re.sub(r'\[[0-9a-f]+\]', '', self.names[a])
        for p in (r'<*&*(?:dyn )?((?:rdil_\w+|main|blank|core|alloc|std|hashbrown)::\w+)',):
            m = re.search(p, n)
            if m:
                return m[1]
        return n[:40] if self.kind[a] in 'tT' else '(data)'

    def match(self, what):
        r = re.compile(what)
        return {a for a, n in self.names.items() if r.search(n)}

    def dominators(self):
        order, seen, stack = [], set(), [(None, iter(sorted(self.roots)))]
        pred = collections.defaultdict(list)
        while stack:
            at, it = stack[-1]
            for b in it:
                if b not in seen:
                    seen.add(b)
                    stack.append((b, iter(sorted(self.refs.get(b, ())))))
                    break
            else:
                stack.pop()
                if at is not None:
                    order.append(at)
        order.reverse()
        num = {a: i + 1 for i, a in enumerate(order)}
        for a in order:
            for b in self.refs.get(a, ()):
                pred[b].append(a)
        idom = {0: 0}
        node = [None] + order

        def meet(x, y):
            while x != y:
                while x > y:
                    x = idom[x]
                while y > x:
                    y = idom[y]
            return x
        moved = True
        while moved:
            moved = False
            for i, a in enumerate(order, 1):
                new = 0 if a in self.roots else None
                for p in pred[a]:
                    q = num[p]
                    if q in idom:
                        new = q if new is None else meet(q, new)
                if new is not None and idom.get(i) != new:
                    idom[i] = new
                    moved = True
        kept = [0] * (len(order) + 1)
        for i in range(len(order), 0, -1):
            kept[i] += self.size[node[i]]
            kept[idom[i]] += kept[i]
        return {node[i]: kept[i] for i in range(1, len(order) + 1)}

    def by_module(self, only=None):
        c = collections.Counter()
        for a in (self.size if only is None else only):
            c[self.module(a)] += self.size[a]
        return c


def table(rows, total, n):
    for name, v in rows[:n]:
        print(f'{v:>9,} {100 * v / max(total, 1):5.1f}%  {name[:190]}')


def main():
    lib = Lib(sys.argv[1])
    cmd, args = (sys.argv[2] if len(sys.argv) > 2 else 'modules'), sys.argv[3:]
    total = sum(lib.size.values())
    live = lib.reached()
    print(f'{total:,} bytes in {len(lib.size):,} symbols, {sum(lib.size[a] for a in live):,} reached from {len(lib.roots)} exports')
    if cmd == 'modules':
        table(lib.by_module().most_common(), total, int(args[0]) if args else 60)
    elif cmd == 'retained':
        n = int(args[0]) if args else 80
        kept = lib.dominators()
        want = re.compile(args[1]) if len(args) > 1 else None
        rows = sorted(((lib.names[a], v) for a, v in kept.items() if not want or want.search(lib.names[a])), key=lambda r: -r[1])
        table(rows, total, n)
    elif cmd == 'why':
        goal = lib.match(args[0])
        prev, todo = {r: None for r in lib.roots}, collections.deque(sorted(lib.roots))
        while todo:
            a = todo.popleft()
            for b in sorted(lib.refs.get(a, ())):
                if b not in prev:
                    prev[b] = a
                    todo.append(b)
        for a in sorted(goal & prev.keys(), key=lambda a: -lib.size[a])[:int(args[1]) if len(args) > 1 else 5]:
            chain = []
            while a is not None:
                chain.append(a)
                a = prev[a]
            print()
            for a in reversed(chain):
                print(f'  {lib.size[a]:>7,}  {lib.names[a][:180]}')
    elif cmd == 'who':
        goal = lib.match(args[0])
        back = collections.defaultdict(set)
        for a, bs in lib.refs.items():
            for b in bs & goal:
                back[b].add(a)
        for b in sorted(goal, key=lambda b: -lib.size[b])[:40]:
            print(f'\n{lib.size[b]:>7,}  {lib.names[b][:180]}')
            for a in sorted(back[b], key=lambda a: -lib.size[a])[:12]:
                print(f'           <- {lib.names[a][:170]}')
    elif cmd == 'into':
        goal = lib.match(args[0])
        back = collections.defaultdict(set)
        for a, bs in lib.refs.items():
            if a not in goal and a in live:
                for b in bs & goal:
                    back[b].add(a)
        for b in sorted(back, key=lambda b: -lib.size[b]):
            print(f'{lib.size[b]:>7,}  {lib.names[b][:110]}  <-  ' + ' | '.join(lib.names[a][:80] for a in sorted(back[b], key=lambda a: -lib.size[a])[:4]))
    elif cmd in ('cut', 'only'):
        goal = lib.match(args[0])
        gone = live - lib.reached(goal)
        print(f'{sum(lib.size[a] for a in gone):,} bytes go with {len(goal & live)} matches')
        if cmd == 'cut':
            table(lib.by_module(gone).most_common(), total, 40)
        else:
            table(sorted(((lib.names[a], lib.size[a]) for a in gone), key=lambda r: -r[1]), total, 60)
    elif cmd in ('lines', 'inlined'):
        at = max(lib.match(args[0]), key=lambda a: lib.size[a])
        n = int(args[1]) if len(args) > 1 else 60
        print(f'{lib.size[at]:,}  {lib.names[at]}')
        asked = '\n'.join(hex(a) for a in range(at, at + lib.size[at], 4))
        out = subprocess.run([os.path.join(BIN, 'llvm-symbolizer'), '-C', '--inlines', '--output-style=LLVM', f'--obj={lib.path}'], input=asked, capture_output=True, text=True, errors='replace').stdout
        c, text = collections.Counter(), {}
        for block in out.strip().split('\n\n'):
            f = block.split('\n')
            if cmd == 'lines':
                where = f[-1].rsplit(':', 1)[0] # the outermost frame: the function itself
                file, _, line = where.rpartition(':')
                if where not in text:
                    try:
                        text[where] = open(file, encoding='utf-8', errors='replace').read().split('\n')[int(line) - 1].strip()
                    except (OSError, ValueError, IndexError):
                        text[where] = ''
                c[line.rjust(6) + '  ' + text[where]] += 4
            else:
                c[f[-4] if len(f) >= 4 else '(its own code)'] += 4
        table(c.most_common(), lib.size[at], n)
    elif cmd == 'diff':
        b = Lib(args[0]).by_module()
        a = lib.by_module()
        for name, v in sorted(((k, a[k] - b[k]) for k in a.keys() | b.keys()), key=lambda r: -abs(r[1]))[:40]:
            print(f'{v:>+9,}  {name}')
    else:
        sys.exit(__doc__)


main()
