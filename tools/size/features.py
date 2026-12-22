"""Where an unstripped libmain.so's bytes go, by rdil feature (tools/size-report.ps1's
table; DIL's tools/size-report.ps1 groups by source file, rdil by crate and module, which
Rust's symbol names carry).

    python tools/size/features.py <llvm-nm> <library> [<baseline library>] [--app <crate>]

A symbol is charged to the crate (and for rdil-ui, the module) its name is in. Generated
code is the app crate's: a module named like a control of controls is the controls
library, any other a screen. What has no crate in its name (C, data, LTO's merges) is
"C code and data".
"""
import os
import re
import subprocess
import sys
from collections import Counter

RUST = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))

UI_FEATURES = [
    ('animation', r'^(anim|animation|easing|spring|fast)$'),
    ('layouts (Row/Column/Grid/Flow/Stack)', r'^(layouts|container|side)$'),
    ('input and pointer handlers', r'^(input|focus|tap|drag|drop|pinch|mousearea|swipe|mnemonic)$'),
    ('text, rich text and text input', r'^(text|textinput|textbuffer|textlink|input_mask|fontelems)$'),
    ('images and pictures', r'^(image|pictures|icons)$'),
    ('shapes, canvas, layers', r'^(shapes|canvas|layer|glow|perspective)$'),
    ('scrolling', r'^(flick|fling|scrollbar)$'),
    ('views and models', r'^(listview|gridview|pathview|tableview|tablemodel|model|groupmodel|sortfilter|merge)$'),
    ('controls runtime (popups, nav, tips, toasts)', r'^(popup|nav|navigator|tip|toast|checkgroup|menubar|colorpick|file_dialog|pick)$'),
    ('accessibility', r'^a11y$'),
    ('platform (Screen, settings, windows)', r'^(screen|settings|app_window|desktop|taskbar|inbound)$'),
    ('dynamic documents', r'^(dynamic|dynamic_kinds)$'),
    ('runtime core (items, paint, bindings, timers, loaders)', r'.*'),
]

CRATE_FEATURES = {
    'rdil_render': 'renderer',
    'rdil_text': 'text: case, NFC, line breaking, bidi, collation, dates',
    'rdil_core': 'core: arenas, signals, posts, timers',
    'rdil_image': 'image decoders',
    'rdil_regex': 'regex',
    'rdil_json': 'json',
    'rdil_sys': 'platform calls (rdil-sys)',
    'rdil_color': 'dynamic colour',
    'std': 'Rust std', 'core': 'Rust core', 'alloc': 'Rust alloc', 'compiler_builtins': 'Rust compiler builtins',
}


def control_stems():
    out = set()
    for base, _dirs, files in os.walk(os.path.join(RUST, 'controls')):
        for f in files:
            if f.endswith('.dil'):
                out.add(re.sub(r'[^A-Za-z0-9_]', '_', f[:-4]))
    return out


CONTROLS = control_stems()


def feature(name):
    m = re.match(r'(?:<|&)*([A-Za-z_]\w*)(?:\[[0-9a-f]+\])?::(\w+)', name)
    if not m:
        return 'C code and data (SQLite, HarfBuzz, dav1d...; LTO merges)'
    crate, mod = m[1], m[2]
    if crate == 'rdil_ui':
        for f, pat in UI_FEATURES:
            if re.match(pat, mod):
                return 'runtime: ' + f
    if crate.startswith('rdil_host'):
        return 'host (%s)' % crate
    if crate in CRATE_FEATURES:
        return CRATE_FEATURES[crate]
    if crate.startswith('rdil_'):
        return 'module: ' + crate
    if APP and crate not in (APP, 'main'):
        return 'crate: %s' % crate
    # the app crate: its generated modules
    if mod in CONTROLS:
        return 'generated: controls library'
    if mod.startswith('dil_') or mod in ('main', 'android') or not mod[:1].islower():
        return 'app glue'
    return 'generated: screen %s' % mod


def sizes(nm, lib):
    out = subprocess.run([nm, '-S', '-C', '--size-sort', lib], capture_output=True, text=True, errors='replace').stdout
    table = Counter()
    for line in out.splitlines():
        m = re.match(r'[0-9a-f]+ ([0-9a-f]+) (\w) (.*)', line)
        if not m or m[2] in 'bB':
            continue
        table[feature(m[3])] += int(m[1], 16)
    return table


APP = ''


def main():
    global APP
    args = sys.argv[1:]
    if '--app' in args:
        i = args.index('--app')
        APP = args[i + 1].replace('-', '_')
        del args[i:i + 2]
    nm, lib = args[0], args[1]
    now = sizes(nm, lib)
    was = sizes(nm, args[2]) if len(args) > 2 else None
    keys = sorted(set(now) | set(was or ()), key=lambda k: -now.get(k, 0))
    if was is not None:
        print('%-56s %10s %10s %10s' % ('feature', 'before', 'after', 'change'))
        for k in keys:
            b, a = was.get(k, 0), now.get(k, 0)
            print('%-56s %10s %10s %+10d' % (k, format(b, ','), format(a, ','), a - b))
        tb, ta = sum(was.values()), sum(now.values())
        print('%-56s %10s %10s %+10d' % ('TOTAL', format(tb, ','), format(ta, ','), ta - tb))
    else:
        for k in keys:
            print('%-56s %10s' % (k, format(now[k], ',')))
        print('%-56s %10s' % ('TOTAL', format(sum(now.values()), ',')))


if __name__ == '__main__':
    main()
