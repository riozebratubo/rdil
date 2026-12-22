"""R15: the kinds probe's .dilmap against its golden copy (rdil's copy of
tests/debugger-lines/golden_check.py).

    python tests/debugger-lines/golden_check.py [--update]

Runs target/debug/rdilc --debug-lines on kinds/kinds.dil into a scratch folder,
puts $RUST for the repository's path and $OUT for the folder, and compares the .dilmap with
golden/kinds.rs.dilmap (--update rewrites the golden). Also checks it parses as JSON and
that check_lines.py's rule holds.
"""
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.abspath(os.path.join(HERE, '..', '..'))
RDILC = os.environ.get('RDILC') or os.path.join(RUST, 'target', 'debug', 'rdilc.exe' if os.name == 'nt' else 'rdilc')
SRC = os.path.join(HERE, 'kinds', 'kinds.dil')
GOLDEN = os.path.join(HERE, 'golden', 'kinds.rs.dilmap')


def main():
    out = tempfile.mkdtemp(prefix='dilmap-')
    r = subprocess.run([RDILC, SRC, '-o', out, '--controls', os.path.join(RUST, 'controls'), '--style', 'material', '--debug-lines'],
                       capture_output=True, text=True)
    if r.returncode:
        print(r.stderr)
        sys.exit(1)
    path = os.path.join(out, 'kinds.rs.dilmap')
    text = open(path, encoding='utf-8').read()
    json.loads(text)
    norm = text.replace(RUST.replace('\\', '/'), '$RUST').replace(out.replace('\\', '/'), '$OUT')
    if '--update' in sys.argv or not os.path.exists(GOLDEN):
        os.makedirs(os.path.dirname(GOLDEN), exist_ok=True)
        open(GOLDEN, 'w', encoding='utf-8', newline='\n').write(norm)
        print('golden written:', GOLDEN)
    else:
        want = open(GOLDEN, encoding='utf-8').read()
        if want != norm:
            import difflib
            sys.stdout.writelines(difflib.unified_diff(want.splitlines(True), norm.splitlines(True), 'golden', 'now'))
            print('FAILED: the .dilmap differs from the golden')
            sys.exit(1)
        print('dilmap matches the golden')
    r = subprocess.run([sys.executable, os.path.join(HERE, 'check_lines.py'), SRC, path])
    sys.exit(r.returncode)


if __name__ == '__main__':
    main()
