"""rdil's LLDB formatters (R15, DECISIONS.md D75; DIL's dil/debug/dil_lldb.py for rdil).

rdil-dap imports it into lldb-dap after Rust's own (the toolchain's lldb_lookup.py, which
shows String, Vec, Option, HashMap...). By hand:

    command script import <repo>/rust/debugger/lldb/rdil_lldb.py
    rdil-maps <folder with .dilmap files>      # optional: DIL names for components

What it shows:
  rdil_ui::values::Color          #RRGGBBAA, as DIL writes a colour
  rdil_ui::values::Rect           {x y w h}
  rdil_ui::values::Size           w x h
  Point / Vec2                    (x, y)
  rdil_core::bits::Bits<N>        the slot numbers that are set ("clean" when none)
  rdil_ui::generated::DirtyBits   the same, for a component's dirty slots
  rdil_ui::item::ItemId           item #index (an element is an id into the context's tree)
  a generated component           with .dilmap files loaded (rdil-maps, or RDIL_DILMAPS, a
                                  ';'-separated list of folders): its DIL properties by
                                  name, its elements by id, then [Rust] for the fields as
                                  Rust has them. Without a map, nothing changes.

The same module serves Windows (a PDB) and Android/Linux (DWARF).
"""
import json
import os

import lldb


def _child(v, name):
    c = v.GetChildMemberWithName(name)
    if not c.IsValid():
        c = v.GetNonSyntheticValue().GetChildMemberWithName(name)
    return c


def _f(v, name):
    try:
        return float(_child(v, name).GetValue())
    except (TypeError, ValueError):
        return 0.0


def _num(x):
    return '%g' % x


def color_summary(valobj, _dict):
    v = _child(valobj, 'v').GetValueAsUnsigned(0)
    r, g, b, a = v & 0xFF, (v >> 8) & 0xFF, (v >> 16) & 0xFF, (v >> 24) & 0xFF
    return '#%02x%02x%02x%02x' % (r, g, b, a)


def rect_summary(valobj, _dict):
    return '{%s %s %s %s}' % tuple(_num(_f(valobj, n)) for n in ('x', 'y', 'w', 'h'))


def size_summary(valobj, _dict):
    return '%s x %s' % (_num(_f(valobj, 'w')), _num(_f(valobj, 'h')))


def point_summary(valobj, _dict):
    return '(%s, %s)' % (_num(_f(valobj, 'x')), _num(_f(valobj, 'y')))


def bits_summary(valobj, _dict):
    v = valobj.GetNonSyntheticValue()
    if not _child(v, 'maybe').GetValueAsUnsigned(0):
        return 'clean'
    words = _child(v, 'words')
    set_bits = []
    for i in range(words.GetNumChildren()):
        w = words.GetChildAtIndex(i).GetValueAsUnsigned(0)
        for b in range(64):
            if w >> b & 1:
                set_bits.append(i * 64 + b)
    if not set_bits:
        return 'clean'
    shown = ', '.join(str(b) for b in set_bits[:16])
    return 'set {%s%s}' % (shown, ', ...' if len(set_bits) > 16 else '')


def dirty_summary(valobj, _dict):
    s = bits_summary(_child(valobj.GetNonSyntheticValue(), 'bits'), _dict)
    return 'clean' if s == 'clean' else 'dirty ' + s[4:]


def idx_summary(valobj, _dict):
    v = valobj.GetNonSyntheticValue()
    return '#%d (generation %d)' % (_child(v, 'index').GetValueAsUnsigned(0), _child(v, 'generation').GetValueAsUnsigned(0))


def item_summary(valobj, _dict):
    v = valobj.GetNonSyntheticValue()
    inner = _child(v, '__0')
    if not inner.IsValid():
        inner = v.GetChildAtIndex(0)
    return 'item #%d' % _child(inner, 'index').GetValueAsUnsigned(0)


# --------------------------------------------------------------------------
# Components, named from the .dilmap
# --------------------------------------------------------------------------

# "Kinds" -> {"props": [(dil name, field)], "elements": [(id, field)]}
_maps = {}
_loaded = set()


def load_dilmaps(folder):
    """Reads every *.dilmap in `folder` and below. Returns how many components."""
    n = 0
    if not folder or folder in _loaded or not os.path.isdir(folder):
        return 0
    _loaded.add(folder)
    for base, _dirs, files in os.walk(folder):
        for f in files:
            if not f.endswith('.dilmap'):
                continue
            try:
                m = json.load(open(os.path.join(base, f), encoding='utf-8'))
            except (OSError, ValueError):
                continue
            if not m.get('rdil'):
                continue
            for c in m.get('components', []):
                _maps[c['rust']] = {
                    'props': [(p['name'], p['rust']) for p in c.get('properties', [])],
                    'elements': [(e['id'] or e['name'], e['rust']) for e in c.get('elements', []) if e.get('id')],
                }
                n += 1
    return n


def _component_map(sbtype):
    name = sbtype.GetCanonicalType().GetUnqualifiedType().GetName()
    for prefix in ('class ', 'struct '):
        if name.startswith(prefix):
            name = name[len(prefix):]
    if '<' in name:
        return None
    return _maps.get(name.rsplit('::', 1)[-1])


def is_component(sbtype, _dict):
    if not _maps:
        return False
    if sbtype.GetTypeClass() not in (lldb.eTypeClassClass, lldb.eTypeClassStruct):
        return False
    return _component_map(sbtype) is not None


class ComponentChildren:
    """A component's DIL properties, then its elements by id, then [Rust]."""

    def __init__(self, valobj, _dict):
        self.valobj = valobj
        self.kids = []

    def _object(self):
        v = self.valobj.GetNonSyntheticValue()
        if v.GetType().IsPointerType() or v.GetType().IsReferenceType():
            v = v.Dereference().GetNonSyntheticValue()
        return v

    def update(self):
        v = self._object()
        kids = []
        if self.valobj.GetName() == '[Rust]':
            for i in range(v.GetNumChildren()):
                c = v.GetChildAtIndex(i)
                kids.append((c.GetName(), c))
            self.kids = kids
            return False
        m = _component_map(v.GetType()) or {'props': [], 'elements': []}
        for name, member in m['props']:
            c = v.GetChildMemberWithName(member)
            if c.IsValid():
                kids.append((name, c))
        for name, member in m['elements']:
            c = v.GetChildMemberWithName(member)
            if c.IsValid():
                kids.append((name, c))
        kids.append(('[Rust]', v))
        self.kids = kids
        return False

    def num_children(self):
        return len(self.kids)

    def get_child_index(self, name):
        for i, (n, _c) in enumerate(self.kids):
            if n == name:
                return i
        return -1

    def get_child_at_index(self, i):
        if i < 0 or i >= len(self.kids):
            return None
        name, c = self.kids[i]
        v = self._object()
        if name == '[Rust]':
            return v.CreateValueFromAddress('[Rust]', v.GetLoadAddress(), v.GetType())
        if self.valobj.GetName() == '[Rust]':
            return c
        return v.CreateChildAtOffset(name, c.GetLoadAddress() - v.GetLoadAddress(), c.GetType())

    def has_children(self):
        return True


def component_summary(valobj, _dict):
    if valobj.GetName() == '[Rust]':
        return 'fields'
    t = valobj.GetNonSyntheticValue().GetType()
    if t.IsPointerType() or t.IsReferenceType():
        t = t.GetPointeeType() if t.IsPointerType() else t.GetDereferencedType()
    m = _component_map(t)
    if not m:
        return ''
    return '%d properties, %d elements' % (len(m['props']), len(m['elements']))


def _cmd_rdil_maps(debugger, command, result, _dict):
    total = 0
    for folder in command.split(';'):
        total += load_dilmaps(folder.strip().strip('"'))
    result.AppendMessage('rdil-maps: %d components named from .dilmap files' % total)


def __lldb_init_module(debugger, _dict):
    me = __name__
    # Not debugger.HandleCommand: inside lldb-dap on Windows that writes to a stream the
    # adapter has replaced, and the CRT ends the process.
    interp = debugger.GetCommandInterpreter()

    def run(cmd):
        res = lldb.SBCommandReturnObject()
        interp.HandleCommand(cmd, res)
        return res

    run('type category define rdil')
    run('type summary add -w rdil -F %s.color_summary rdil_ui::values::Color' % me)
    run('type summary add -w rdil -F %s.rect_summary rdil_ui::values::Rect' % me)
    run('type summary add -w rdil -F %s.size_summary rdil_ui::values::Size' % me)
    run('type summary add -w rdil -F %s.point_summary -x "^rdil_[a-z_]+::([a-z_]+::)*(Point|Vec2)$"' % me)
    run('type summary add -w rdil -F %s.bits_summary -x "^rdil_core::bits::Bits<.+>$"' % me)
    run('type summary add -w rdil -F %s.dirty_summary -x "^rdil_ui::generated::DirtyBits<.+>$"' % me)
    run('type summary add -w rdil -F %s.idx_summary -x "^rdil_core::arena::Idx<.+>$"' % me)
    run('type summary add -w rdil -F %s.item_summary rdil_ui::item::ItemId' % me)
    run('type summary add -w rdil -F %s.component_summary --recognizer-function %s.is_component' % (me, me))
    run('type synthetic add -w rdil -l %s.ComponentChildren --recognizer-function %s.is_component' % (me, me))
    run('command script add -f %s._cmd_rdil_maps rdil-maps' % me)
    run('type category enable rdil')
    for folder in os.environ.get('RDIL_DILMAPS', '').split(';'):
        load_dilmaps(folder.strip())
