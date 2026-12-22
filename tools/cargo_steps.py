#!/usr/bin/env python3
"""tools/cargo_steps.py -- "[n/N] <crate>" lines for a cargo build, as Ninja prints its steps:
what tools/cargo-steps.ps1 is on Windows (change them together). buildall's progress bar and
log read them; nothing is printed unless RDIL_STEPS=1.

    n=$(python3 -I tools/cargo_steps.py --count build -p app ...)     # the cargo arguments
    cargo build -p app ... | python3 -I tools/cargo_steps.py --filter <messages file> "$n"

--count prints N, the number of units cargo's unit graph has for these arguments (each a crate
compiled or a build script run); 0 when RDIL_STEPS is not 1 or cargo cannot say. --filter
copies cargo's JSON messages (its standard output) to <messages file> and prints a step for
each compiler-artifact or build-script-executed message, fresh ones too, so a build with
nothing to do runs straight to N/N.

build_android.py imports count() and Steps.
"""
import json
import os
import re
import subprocess
import sys

PACKAGE = re.compile(r'([A-Za-z0-9_\-]+)[#@][^#@]*$')   # a package id ends ".../name#1.0.0" or "...#name@1.0.0"


def count(cargo_args, cwd=None, env=None):
    """N for `cargo <cargo_args>`; 0 when RDIL_STEPS is not 1 or cargo cannot say."""
    if os.environ.get('RDIL_STEPS') != '1':
        return 0
    try:
        done = subprocess.run(['cargo'] + list(cargo_args) + ['--unit-graph', '-Zunstable-options'],
                              cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        if done.returncode != 0:
            return 0
        return len(json.loads(done.stdout).get('units', []))
    except (OSError, ValueError, AttributeError):
        return 0


class Steps:
    """Prints a step for each of cargo's JSON messages that is one; nothing when total is 0."""

    def __init__(self, total):
        self.total, self.done = total, 0

    def line(self, line):
        if self.total <= 0 or not line.startswith('{'):
            return
        try:
            m = json.loads(line)
        except ValueError:
            return
        reason = m.get('reason')
        if reason not in ('compiler-artifact', 'build-script-executed'):
            return
        found = PACKAGE.search(m.get('package_id', ''))
        pkg = found.group(1) if found else ''
        if reason == 'build-script-executed':
            what = f'{pkg} (build script run)'
        else:
            what = (m.get('target') or {}).get('name') or pkg
        self.done = min(self.done + 1, self.total)
        print(f'[{self.done}/{self.total}] {what}', flush=True)


def main():
    a = sys.argv[1:]
    if len(a) >= 2 and a[0] == '--count':
        print(count(a[1:]))
        return
    if len(a) == 3 and a[0] == '--filter':
        try:
            steps = Steps(int(a[2]))
        except ValueError:
            steps = Steps(0)
        sys.stdin.reconfigure(encoding='utf-8', errors='replace')
        with open(a[1], 'w', encoding='utf-8', errors='replace', newline='\n') as out:
            for line in sys.stdin:
                out.write(line)
                steps.line(line)
        return
    sys.exit(__doc__)


if __name__ == '__main__':
    main()
