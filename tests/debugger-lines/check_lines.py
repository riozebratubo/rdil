"""R15 (rdil's tests/debugger-lines): is every DIL statement in the .dilmap?

    python tests/debugger-lines/check_lines.py <file.dil> <generated.rs.dilmap> [binary.pdb|exe]

The lines of <file.dil> marked `// L` are the statements that must be steppable. Checked:
  1. the .dilmap maps some line of the generated .rs to each (rdilc --debug-lines);
  2. with a binary (an exe with its PDB beside it, or an unstripped .so), LLDB can set a
     breakpoint on one of those .rs lines for each: they are in the line table.
Exit 0 when nothing is missing.
"""
import json
import os
import re
import subprocess
import sys

RUST = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
REPO = os.environ.get("DIL_ROOT") or os.path.join(os.path.dirname(RUST), "dil")   # DIL's checkout
LLDB = os.path.join(REPO, 'dil', 'third_party', 'lldb', 'bin', 'lldb.exe')


def marked(dil):
    out = set()
    for n, line in enumerate(open(dil, encoding='utf-8'), 1):
        if not line.lstrip().startswith('//') and re.search(r'//\s*L\b', line):
            out.add(n)
    return out


def map_lines(dilmap):
    m = json.load(open(dilmap, encoding='utf-8'))
    by_dil = {}
    for rs, dil in m['lines']:
        by_dil.setdefault(dil, []).append(rs)
    return m, by_dil


def resolvable(binary, rs_file, wanted):
    """The dil lines one of whose .rs lines LLDB resolves to an address."""
    cmds = []
    order = []
    for dil, rss in sorted(wanted.items()):
        for rs in rss:
            cmds += ['-o', 'breakpoint set -f %s -l %d' % (os.path.basename(rs_file), rs)]
            order.append(dil)
    p = subprocess.run([LLDB, '-b'] + cmds + [binary], capture_output=True, text=True, errors='replace')
    got = set()
    replies = re.findall(r'Breakpoint \d+: (.*)', p.stdout)
    for dil, reply in zip(order, replies):
        if 'where =' in reply or re.match(r'[1-9]\d* locations', reply):
            got.add(dil)
    return got


def main():
    dil, dilmap = sys.argv[1], sys.argv[2]
    binary = sys.argv[3] if len(sys.argv) > 3 else None
    want = marked(dil)
    m, by_dil = map_lines(dilmap)
    ok = True
    got = set(by_dil)
    miss = sorted(want - got)
    print('%d marked statement lines; %d in the .dilmap%s' % (len(want), len(want & got), '' if not miss else ', MISSING ' + str(miss)))
    ok = ok and not miss
    if binary:
        got = resolvable(binary, m['rs'], {d: by_dil[d] for d in want if d in by_dil})
        miss = sorted(want - got)
        print('line table of %s: %d of %d%s' % (os.path.basename(binary), len(want & got), len(want), '' if not miss else ', MISSING ' + str(miss)))
        ok = ok and not miss
    print('OK' if ok else 'FAILED')
    sys.exit(0 if ok else 1)


if __name__ == '__main__':
    main()
