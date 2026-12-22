"""The linter's own cases.

Each .dil under tests/tooling-format-lint/lint-cases is linted with `rdilc --lint`.
A line that ends with `// expect <rule>[, <rule>]` must give exactly those
findings; every other line must give none. Under errors/, whose .dillint makes
a rule an error, the run must also fail (exit 1) and say the unknown rule.

A case whose FIRST line contains `lint-flags: no-accessibility` is linted
without --accessibility -- the default configuration, where the loader strips
Accessible.* before the linter sees the file (dilc review 2026-10-18).

    python tests/tooling-format-lint/lint-cases.py
"""
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# rdil's copy (R15): target/debug/rdilc, or $RDILC; ROOT is rust/
DILC = os.environ.get('RDILC') or os.path.join(ROOT, 'target', 'debug', 'rdilc.exe' if os.name == 'nt' else 'rdilc')
HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'lint-cases')


def expected(path):
    want = set()
    for n, line in enumerate(open(path, encoding='utf-8').read().split('\n'), 1):
        m = re.search(r'//\s*expect\s+([a-z0-9, -]+)$', line.rstrip())
        if m:
            for r in m.group(1).split(','):
                if r.strip():
                    want.add((n, r.strip()))
    return want


def main():
    failed = passed = 0
    for d, _, names in os.walk(HERE):
        for name in sorted(names):
            if not name.endswith('.dil'):
                continue
            path = os.path.join(d, name)
            rel = os.path.relpath(path, HERE)
            args = [DILC, '--lint', path, '--controls', os.path.join(ROOT, 'controls'),
                    '--style', 'material']
            with open(path, encoding='utf-8') as f:
                first = f.readline()
            if 'no-accessibility' not in first:
                args.append('--accessibility')
            p = subprocess.run(args, capture_output=True)
            text = (p.stdout + p.stderr).decode('utf-8', 'replace')
            got = set()
            other = []
            for line in text.splitlines():
                m = re.match(r'.*?:(\d+):\d+: (warning|error): .* \[([a-z0-9-]+)\]$', line)
                if m:
                    got.add((int(m.group(1)), m.group(3)))
                elif (line.strip() and '.dillint' not in line
                      and 'does not ask for accessibility' not in line):
                    other.append(line)
            want = expected(path)
            ok = got == want and not other
            if rel.startswith('errors'):
                ok = ok and p.returncode == 1 and "unknown rule 'no-such-rule'" in text
            else:
                ok = ok and p.returncode == 0
            if ok:
                passed += 1
                print('PASS  %s' % rel)
                continue
            failed += 1
            print('FAIL  %s (exit %d)' % (rel, p.returncode))
            for x in sorted(want - got):
                print('      missing  line %d %s' % x)
            for x in sorted(got - want):
                print('      extra    line %d %s' % x)
            for x in other[:5]:
                print('      ' + x[:200])
    print('\n%d passed, %d failed' % (passed, failed))
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
