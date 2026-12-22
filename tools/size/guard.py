"""Puts an optional kind's flag (rdil_core::used) in front of an accessor:

  python tools/size/guard.py <file.rs> <Type> <fn> [<fn> ...]

`pub fn shape(&self, id: ItemId) -> Option<&Shape> { body }` becomes an always-inlined
check of `Shape::used()` that answers None, false or nothing, and `shape_made`, the body as
it was. The check has to be inlined at every caller: what stands behind the accessor there
is only dropped where the caller itself sees the constant.
"""
import re
import sys


def guard(src, ty, name):
    free = name.startswith('::')
    name = name.removeprefix('::')
    n = len(re.findall(r'^ *(?:pub(?:\([a-z]+\))? )?fn ' + name + r'[<(]', src, re.M))
    if f'fn {name}_made' in src:
        return src
    if n > 1 and not free:
        sys.exit(f'{n} functions called {name}: ::{name} for the one outside every impl')
    m = re.search(('^()' if free else r'^( *)') + r'((?:pub(?:\([a-z]+\))? )?)fn ' + name + r'(<[^(]*>)?\((.*?)\)(?: -> (.*?))? \{\n', src, re.M)
    if not m:
        sys.exit(f'no fn {name}')
    ind, vis, gen, args, ret = m[1], m[2], m[3] or '', m[4], m[5] or ''
    names = []
    depth, cur = 0, ''
    for ch in args + ',':
        if ch in '(<[':
            depth += 1
        elif ch in ')>]':
            depth -= 1
        if ch == ',' and depth == 0:
            if cur.strip():
                names.append(cur.strip())
            cur = ''
        else:
            cur += ch
    own = names and re.fullmatch(r'&(mut )?self|self', names[0])
    pass_on = ', '.join(n.split(':')[0].replace('mut ', '').strip() for n in names[1 if own else 0:])
    call = f'self.{name}_made({pass_on})' if own else f'{name}_made({pass_on})'
    none = '' if not ret else 'None' if ret.startswith('Option') else 'false' if ret == 'bool' else 'Default::default()'
    on = f'<{ty} as rdil_core::used::Optional>::used().on()'
    body = f'if {on} {{ {call} }} else {{ {none} }}' if ret else f'if {on} {{\n{ind}        {call}\n{ind}    }}'
    arrow = f' -> {ret}' if ret else ''
    sig = re.sub(r'\bmut (\w+:)', r'\1', args)
    head = f'{ind}#[inline(always)]\n{ind}{vis}fn {name}{gen}({sig}){arrow} {{\n{ind}    {body}\n{ind}}}\n\n{ind}fn {name}_made{gen}({args}){arrow} {{\n'
    return src[:m.start()] + head + src[m.end():]


def main():
    path, ty, names = sys.argv[1], sys.argv[2], sys.argv[3:]
    s = open(path, encoding='utf-8', newline='').read()
    crlf = '\r\n' in s
    s = s.replace('\r\n', '\n')
    for n in names:
        s = guard(s, ty, n)
    if crlf:
        s = s.replace('\n', '\r\n')
    open(path, 'w', encoding='utf-8', newline='').write(s)


main()
