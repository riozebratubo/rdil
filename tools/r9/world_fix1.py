# R9: the preview world's first compile fixes (draw-list signatures, Hwnd(isize), the
# pacer's vsync argument). One-off.
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
p = f'{root}/preview/world/src/world.rs'
s = open(p, encoding='utf-8').read()


def v2(m):
    return f'Vec2::new({m.group(1)}, {m.group(2)})'


def fix_call(name, tail_old, tail_new):
    global s
    pat = re.compile(r'dl\.' + name + r'\(\(([^,()]+(?:\([^()]*\))?[^,()]*), ([^()]+?)\), \(([^,()]+), ([^()]+?)\), ([A-Z_]+)' + re.escape(tail_old) + r'\)')
    s = pat.sub(lambda m: f'dl.{name}(Vec2::new({m.group(1)}, {m.group(2)}), Vec2::new({m.group(3)}, {m.group(4)}), {m.group(5)}{tail_new})', s)


fix_call('add_rect_filled', '', ', Corners::default(), Flush::default()')
fix_call('add_rect', ', 0.0, 1.0', ', Corners::default(), 1.0')
assert 'add_rect_filled((' not in s and 'add_rect((' not in s, 'left unconverted'
s = s.replace('self.pacer.step(t0) as f64', 'self.pacer.step(t0, 0.0) as f64')
s = s.replace('use rdil_render::draw::{ClipRect, DrawList};', 'use rdil_render::draw::{ClipRect, Corners, DrawList, Flush, Vec2};')
open(p, 'w', encoding='utf-8').write(s)

p = f'{root}/preview/world/src/lib.rs'
s = open(p, encoding='utf-8').read()
s = s.replace('Hwnd::from_raw(', 'Hwnd(')
open(p, 'w', encoding='utf-8').write(s)
