#!/usr/bin/env python3
"""Every .req in git through dilc and rdilc, alone (`x.req -o dir`), with and without
--dump-secrets: the .http and curl files must be the same, but for the compiler's name.

    python tools/rdilc-dev/req_http_parity.py [dilc.exe] [rdilc.exe]      (from the repository's root)

A .req only one of them takes (a `native "..."` body is C++ for one and Rust for the other) is
counted apart.
"""
import os
import subprocess
import sys
import tempfile

RUST = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
ROOT = os.environ.get("DIL_ROOT") or os.path.join(os.path.dirname(RUST), "dil")   # DIL's checkout
DILC = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, 'build', 'dilc', 'bin', 'dilc.exe')
RDILC = sys.argv[2] if len(sys.argv) > 2 else os.path.join(RUST, 'target', 'release', 'rdilc.exe')


def run(exe, req, secrets):
    with tempfile.TemporaryDirectory() as d:
        folder, name = os.path.split(os.path.join(ROOT, req))
        args = [exe, name, '-o', d] + (['--dump-secrets'] if secrets else [])
        r = subprocess.run(args, capture_output=True, cwd=folder)
        out = {}
        for ext in ('http', 'curl.sh'):
            p = os.path.join(d, name + '.' + ext)
            if r.returncode == 0 and os.path.exists(p):
                out[ext] = open(p, 'rb').read().replace(b'\r\n', b'\n').replace(b'rdilc', b'dilc')
        return out, (r.stdout + r.stderr).decode('utf-8', 'replace')


def main():
    files = subprocess.run(['git', 'ls-files', '*.req'], capture_output=True, text=True, cwd=ROOT).stdout.split('\n')
    files = [f for f in files if f]
    files.append(os.path.join(RUST, 'tools', 'rdilc-dev', 'http_secrets.req'))   # rdil's (in git or not yet)
    files = sorted(set(files))
    same = differ = neither = one = 0
    for f in files:
        for secrets in (False, True):
            (a, ea), (b, eb) = run(DILC, f, secrets), run(RDILC, f, secrets)
            if not a and not b:
                neither += 1
            elif not a or not b:
                one += 1
                print('only %s: %s: %s' % ('dilc' if a else 'rdilc', f, (eb if a else ea).strip().split('\n')[0][:140]))
            elif a == b:
                same += 1
            else:
                differ += 1
                for ext in a:
                    for x, y in zip(a[ext].split(b'\n'), b[ext].split(b'\n')):
                        if x != y:
                            print('%s.%s\n  dilc  %r\n  rdilc %r' % (f, ext, x[:200], y[:200]))
                            break
    print('%d files, twice each: %d the same, %d differ, %d taken by one compiler, %d by neither' % (len(files), same, differ, one, neither))
    return 1 if differ else 0


sys.exit(main())
