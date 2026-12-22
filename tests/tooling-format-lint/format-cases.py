"""The formatter's own cases.

Every `<name>.in.<ext>` under tests/tooling-format-lint/format-cases is formatted and
compared with `<name>.out.<ext>`, and the .out is formatted again and must come
back unchanged. A directory with a `.dilformat` in it is formatted with what it
says (indent2/: two spaces).

    python tests/tooling-format-lint/format-cases.py [--update]

--update rewrites the .out files from what the formatter writes now, for when
a rule changed on purpose -- read the diff before committing it.
"""
import difflib
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# rdil's copy (R15): target/debug/rdilc, or $RDILC; ROOT is rust/
DILC = os.environ.get('RDILC') or os.path.join(ROOT, 'target', 'debug', 'rdilc.exe' if os.name == 'nt' else 'rdilc')
HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'format-cases')


def fmt(path):
    p = subprocess.run([DILC, '--format', path], capture_output=True)
    return p.returncode, p.stdout, p.stderr.decode('utf-8', 'replace').strip()


def main():
    update = '--update' in sys.argv
    passed = failed = 0
    for d, _, names in os.walk(HERE):
        for n in sorted(names):
            if '.in.' not in n:
                continue
            src = os.path.join(d, n)
            want_path = os.path.join(d, n.replace('.in.', '.out.'))
            rel = os.path.relpath(src, HERE)
            code, got, err = fmt(src)
            if code != 0 or err:
                failed += 1
                print('FAIL  %s: %s' % (rel, err or 'exit %d' % code))
                continue
            if update:
                open(want_path, 'wb').write(got)
            want = open(want_path, 'rb').read() if os.path.exists(want_path) else b''
            ok = got == want
            code2, again, err2 = fmt(want_path)
            stable = code2 == 0 and again == want
            if ok and stable:
                passed += 1
                print('PASS  %s' % rel)
                continue
            failed += 1
            print('FAIL  %s%s' % (rel, '' if ok else ' (differs from %s)' % os.path.basename(want_path)))
            if not ok:
                diff = difflib.unified_diff(want.decode().splitlines(), got.decode().splitlines(),
                                            'expected', 'got', lineterm='', n=1)
                print('\n'.join('      ' + x for x in list(diff)[:30]))
            if not stable:
                print('      the expected output does not format to itself')
    print('\n%d passed, %d failed' % (passed, failed))
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
