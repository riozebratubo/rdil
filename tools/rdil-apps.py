#!/usr/bin/env python3
"""The apps the POSIX build-all scripts build (tools/rdil-apps.ps1's twin, for bash 3.2).

    python3 -I tools/rdil-apps.py <platform> [<rust dir>]   # one "dir<TAB>variant<TAB>label" line an app build

An app is a folder with a Cargo.toml under samples/ (at any depth up to 4, target/build/out folders
skipped), and under an apps folder when one is given (--apps). It is built for a platform when
its Manifest.json's "platforms" lists it, or, with no such list, when it has that platform's own
manifest; once more for each variant it has a platform manifest for (<Stem>.<variant><ext>).
"""
import json
import os
import sys

MANIFEST = {
    'windows': ('WindowsManifest', '.json'),
    'android': ('AndroidManifest', '.xml'),
    'linux': ('LinuxManifest', '.json'),
    'macos': ('MacManifest', '.json'),
}
RUST = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def platforms(d):
    try:
        with open(os.path.join(d, 'Manifest.json'), encoding='utf-8-sig') as f:
            p = json.load(f).get('platforms')
    except (OSError, ValueError, AttributeError):
        return None
    return [str(x) for x in p] if isinstance(p, list) else None


def main():
    apps_dir = ''
    if '--apps' in sys.argv:  # a folder of more apps, labelled from that folder
        i = sys.argv.index('--apps')
        apps_dir = os.path.realpath(sys.argv[i + 1]) if i + 1 < len(sys.argv) else ''
        del sys.argv[i:i + 2]
    apps_only = '--apps-only' in sys.argv  # only --apps DIR's apps: no samples
    if apps_only:
        sys.argv.remove('--apps-only')
    if len(sys.argv) not in (2, 3) or sys.argv[1] not in MANIFEST:
        sys.exit('usage: rdil-apps.py ' + '|'.join(MANIFEST) + ' [<rust dir>] [--apps DIR [--apps-only]]')
    plat = sys.argv[1]
    rust = os.path.realpath(sys.argv[2]) if len(sys.argv) == 3 else RUST
    stem, ext = MANIFEST[plat]
    dirs = []
    tops = ([] if apps_only else [os.path.join(rust, 'samples')]) + ([apps_dir] if apps_dir and os.path.isdir(apps_dir) else [])
    for top in tops:
        for here, subs, files in os.walk(top):
            subs[:] = sorted(s for s in subs if s not in ('target', 'build', 'out') + (('tests', 'tools') if top == apps_dir else ()) and here.count(os.sep) - top.count(os.sep) < 4)
            if 'Cargo.toml' in files:
                dirs.append(here)
    seen = set()
    for d in dirs:
        if d in seen:
            continue
        seen.add(d)
        p = platforms(d)
        if p is not None and plat not in p:
            continue
        if p is None and not os.path.isfile(os.path.join(d, stem + ext)):
            continue
        base = apps_dir
        rel = os.path.relpath(d, rust) if d.startswith(rust + os.sep) else os.path.relpath(d, base) if base and d.startswith(base + os.sep) else d
        variants = []
        if os.path.isfile(os.path.join(d, stem + ext)) or os.path.isfile(os.path.join(d, 'Manifest.json')):
            variants.append('')
        for f in sorted(os.listdir(d)):
            if f.startswith(stem + '.') and f.endswith(ext) and len(f) > len(stem) + 1 + len(ext):
                variants.append(f[len(stem) + 1:-len(ext)])
        for v in variants:
            print('%s\t%s\t%s' % (d, v, rel + (' (%s)' % v if v else '')))


if __name__ == '__main__':
    main()
