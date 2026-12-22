"""--debug-lines must not change the code: rdilc's Rust for each .dil, with and without it,
compared byte for byte (the map is the only difference). R15.

    python tools/tooling/debug_lines_same.py [--limit N] [roots...]

Default roots: tests, samples, tools/screen-parity/screens, controls.
A file rdilc does not compile either way is skipped.
"""
import os
import subprocess
import sys
import tempfile

RUST = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
RDILC = os.path.join(RUST, 'target', 'debug', 'rdilc.exe' if os.name == 'nt' else 'rdilc')
SKIP = {'target', 'out', 'node_modules', '.git'}


def files(roots):
    for r in roots:
        for d, dirs, fs in os.walk(r):
            dirs[:] = sorted(x for x in dirs if x not in SKIP)
            for f in sorted(fs):
                if f.endswith('.dil') and '.cxx.' not in f:
                    yield os.path.join(d, f)


def emit(path, out, extra):
    os.makedirs(out, exist_ok=True)
    r = subprocess.run([RDILC, path, '-o', out, '--controls', os.path.join(RUST, 'controls'), '--style', 'material'] + extra, capture_output=True)
    if r.returncode:
        return None
    stem = os.path.splitext(os.path.basename(path))[0]
    p = os.path.join(out, stem + '.rs')
    return open(p, 'rb').read() if os.path.exists(p) else None


def main():
    args = sys.argv[1:]
    limit = 10**9
    if '--limit' in args:
        i = args.index('--limit')
        limit = int(args[i + 1])
        del args[i:i + 2]
    roots = args or [os.path.join(RUST, x) for x in ('tests', 'samples', os.path.join('tools', 'screen-parity', 'screens'), 'controls')]
    tmp = tempfile.mkdtemp(prefix='dlsame')
    same = differ = skipped = 0
    for n, path in enumerate(files(roots)):
        if n >= limit:
            break
        a = emit(path, os.path.join(tmp, 'a'), [])
        b = emit(path, os.path.join(tmp, 'b'), ['--debug-lines'])
        if a is None or b is None:
            skipped += 1
            continue
        if a == b:
            same += 1
        else:
            differ += 1
            print('DIFFER', os.path.relpath(path, RUST))
    print('%d same, %d differ, %d not compiled' % (same, differ, skipped))
    return 1 if differ else 0


if __name__ == '__main__':
    sys.exit(main())
