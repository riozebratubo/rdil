"""Highlights the element with a given .dil id in an rdil debug app (by pid), for a window shot.

    python tools/inspect/highlight.py <pid> <id>      # <id> "-" turns it off
"""
import json, socket, sys
pid, want = int(sys.argv[1]), sys.argv[2]
for p in range(47321, 47331):
    try:
        s = socket.create_connection(('127.0.0.1', p), timeout=3)
    except OSError:
        continue
    f = s.makefile('rw', encoding='utf-8', newline='\n')
    def ask(i, op, **kw):
        f.write(json.dumps(dict(id=i, op=op, **kw)) + '\n'); f.flush()
        while True:
            r = json.loads(f.readline())
            if r.get('id') == i:
                return r
    if ask(1, 'hello').get('pid') != pid:
        s.close(); continue
    def walk(n):
        yield n
        for k in n.get('children', []):
            yield from walk(k)
    if want == '-':
        print(ask(3, 'highlight', node=None)); break
    hit = [n for n in walk(ask(2, 'tree')['root']) if n.get('id') == want]
    print(want, hit[0]['x'], hit[0]['y'], hit[0]['w'], hit[0]['h'] if hit else None)
    print(ask(3, 'highlight', node=hit[0]['node']))
    break
