"""D88: drives an rdil debug build's live inspector (crates/rdil-ui/src/inspect.rs), as DIL's
tools/gaps2/inspect_probe.py does -- but only the app whose process id it is given, so a
DIL or rdil app already holding port 47321 is never touched.

    python tools/inspect/inspect_probe.py <pid> [--write]
    python tools/inspect/inspect_probe.py --port 47340 [--write]   # a phone, after adb forward

Finds the port among 47321..47330 whose hello answers that pid, then runs hello, tree,
props, highlight, counts, snapshot and restore, and (with --write) a set of the first
editable int/string/bool/real property, put back afterwards. Exits non-zero when an answer
is wrong. Prints PASS/FAIL lines.
"""
import json
import socket
import sys

args = sys.argv[1:]
write = '--write' in args
args = [a for a in args if a != '--write']
port = None
pid = None
if args and args[0] == '--port':
    port = int(args[1])
elif args:
    pid = int(args[0])
else:
    raise SystemExit(__doc__)


class Conn:
    def __init__(self, port):
        self.s = socket.create_connection(('127.0.0.1', port), timeout=5)
        self.f = self.s.makefile('rw', encoding='utf-8', newline='\n')
        self.n = 0

    def ask(self, op, **kw):
        self.n += 1
        self.f.write(json.dumps(dict(id=self.n, op=op, **kw)) + '\n')
        self.f.flush()
        while True:
            line = self.f.readline()
            if not line:
                raise SystemExit('closed')
            r = json.loads(line)
            if r.get('id') == self.n:
                return r


c = None
if port is None:
    for p in range(47321, 47331):
        try:
            k = Conn(p)
            h = k.ask('hello')
        except OSError:
            continue
        if h.get('pid') == pid:
            c, port = k, p
            break
        k.s.close()
    if c is None:
        raise SystemExit('no inspector answers for pid %d' % pid)
else:
    c = Conn(port)

fails = 0


def check(what, ok, detail=''):
    global fails
    print(('PASS ' if ok else 'FAIL ') + what + (': ' + str(detail) if detail else ''))
    if not ok:
        fails += 1


h = c.ask('hello')
check('hello on port %d' % port, h.get('ok') and h.get('app'), h)
tree = c.ask('tree')
root = tree.get('root', {})


def walk(n):
    yield n
    for k in n.get('children', []):
        yield from walk(k)


items = list(walk(root))
check('tree', tree.get('ok') and len(items) > 1, '%d items, root %s' % (len(items), root.get('kind')))
named = [(n.get('id'), n['kind']) for n in items if n.get('id')]
print('  named:', named[:12])
texts = [n['text'] for n in items if n.get('text')]
print('  texts:', texts[:8])
props = c.ask('props', node=root['node'])
check('props of the root', props.get('ok') and props.get('props'), len(props.get('props', [])))
declared = [p for p in props.get('props', []) if p['from'] == h['app']]
print('  declared:', [(p['name'], p['type'], p['value'], p['editable']) for p in declared][:12])
if write:
    ed = [p for p in declared if p['editable'] and p['type'] in ('int', 'string', 'bool', 'real')]
    if ed:
        p = ed[0]
        new = {'int': 7, 'real': 2.5, 'bool': not p['value'], 'string': 'inspected'}[p['type']]
        r = c.ask('set', node=root['node'], name=p['name'], value=json.dumps(new) if p['type'] != 'string' else new)
        now = [q['value'] for q in c.ask('props', node=root['node'])['props'] if q['name'] == p['name']]
        check('set %s' % p['name'], r.get('ok') and now == [new], now)
        c.ask('set', node=root['node'], name=p['name'], value=json.dumps(p['value']) if p['type'] != 'string' else p['value'])
    ro = [p for p in props.get('props', []) if not p['editable']]
    if ro:
        r = c.ask('set', node=root['node'], name=ro[0]['name'], value='1')
        check('a read-only property refused', not r.get('ok'), r.get('error'))
check('highlight', c.ask('highlight', node=root['node']).get('ok'))
check('highlight off', c.ask('highlight', node=None).get('ok'))
counts = c.ask('counts')
check('counts', counts.get('ok') and counts['counts'].get('components'), '%d components' % len(counts.get('counts', {}).get('components', [])))
snap = c.ask('snapshot').get('state', [])
check('snapshot', len(snap) > 0, '%d properties' % len(snap))
res = c.ask('restore', state=snap).get('result', {})
check('restore', res.get('restored') == len(snap) and res.get('dropped') == 0, res)
check('a gone node', c.ask('props', node='1').get('error') == 'gone')
check('an unknown op', 'unknown op' in c.ask('nope').get('error', ''))
print('%d failed' % fails)
sys.exit(1 if fails else 0)
