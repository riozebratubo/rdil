#!/usr/bin/env python3
"""What an app's modules ship beside its program (DIL's gen/dil_shared_libs.txt), for the Linux
and macOS builders (build.ps1 does the same in PowerShell).

    python3 -I tools/ship.py <cargo json messages> <folder> [<resources folder>]

Reads cargo's --message-format json output, finds every build script's OUT_DIR, and copies what
each rdil_ship.txt there names ("name<TAB>file" lines: a file, or a folder copied whole) into
<folder>/<name>. Prints one line a file: its name and size.

With a resources folder (a Mac bundle's Contents/Resources), only shared libraries go to
<folder> (Contents/MacOS, beside the program); everything else -- data, a folder such as a
plugin's -- goes there, since a bundle's MacOS folder may hold code alone (DIL's dil_ship
puts the same in Contents/Resources).
"""
import json
import os
import shutil
import sys


def main():
    if len(sys.argv) not in (3, 4):
        sys.exit(__doc__)
    messages, folder = sys.argv[1], sys.argv[2]
    resources = sys.argv[3] if len(sys.argv) == 4 else None
    ship = {}
    with open(messages, encoding='utf-8', errors='replace') as f:
        for line in f:
            if not line.startswith('{'):
                continue
            try:
                m = json.loads(line)
            except ValueError:
                continue
            if m.get('reason') != 'build-script-executed':
                continue
            lst = os.path.join(m.get('out_dir', ''), 'rdil_ship.txt')
            if not os.path.isfile(lst):
                continue
            with open(lst, encoding='utf-8') as s:
                for entry in s.read().splitlines():
                    name, _, src = entry.partition('\t')
                    if name and src:
                        ship[name] = src
    for name, src in ship.items():
        library = os.path.isfile(src) and src.endswith(('.dylib', '.so'))
        base = folder if resources is None or library else resources
        dest = os.path.join(base, *name.split('/'))
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        if os.path.isdir(src):
            shutil.copytree(src, dest, dirs_exist_ok=True)
        elif os.path.isfile(src):
            shutil.copy2(src, dest)
            print('%-28s %10d bytes' % (name, os.path.getsize(dest)))
        else:
            sys.exit('ship.py: rdil_ship.txt names %s for %s, and there is nothing there' % (src, name))


if __name__ == '__main__':
    main()
