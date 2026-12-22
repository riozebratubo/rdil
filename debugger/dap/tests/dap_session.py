"""R15: a scripted debug session through rdil-dap on the debug-lines probe.

    python debugger/dap/tests/dap_session.py [--trace <file>]

Needs `cargo build -p rdil-dap` and `cargo build -p debugger-lines --profile rdbg` (in
the repository). Launches the probe under rdil-dap (which runs lldb-dap), with breakpoints set on
lines of tests/debugger-lines/kinds/kinds.dil, and checks that the session speaks .dil:
the stops are on .dil lines, frames are named in DIL's terms, locals have their DIL
names, an expression in DIL's names evaluates, and a step goes one DIL statement. The
probe's window opens for the length of the run; nothing is clicked.
"""
import json
import os
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.abspath(os.path.join(HERE, '..', '..', '..'))
EXE = '.exe' if os.name == 'nt' else ''
DAP = os.path.join(RUST, 'target', 'debug', 'rdil-dap' + EXE)
PROGRAM = os.path.join(RUST, 'target', 'rdbg', 'debugger-lines' + EXE)
KINDS = os.path.join(RUST, 'tests', 'debugger-lines', 'kinds', 'kinds.dil')


class Session:
    def __init__(self, args):
        self.p = subprocess.Popen([DAP] + args, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.seq = 0
        self.responses = {}
        self.events = []
        self.lock = threading.Lock()
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        out = self.p.stdout
        while True:
            length = None
            while True:
                line = out.readline()
                if not line:
                    return
                line = line.strip()
                if not line:
                    if length is not None:
                        break
                    continue
                if line.lower().startswith(b'content-length:'):
                    length = int(line.split(b':')[1])
            msg = json.loads(out.read(length).decode('utf-8'))
            with self.lock:
                if msg.get('type') == 'response':
                    self.responses[msg['request_seq']] = msg
                else:
                    self.events.append(msg)

    def send(self, command, arguments=None):
        self.seq += 1
        body = json.dumps({'seq': self.seq, 'type': 'request', 'command': command, 'arguments': arguments or {}}).encode('utf-8')
        self.p.stdin.write(b'Content-Length: %d\r\n\r\n' % len(body) + body)
        self.p.stdin.flush()
        return self.seq

    def request(self, command, arguments=None, timeout=60):
        s = self.send(command, arguments)
        t0 = time.time()
        while time.time() - t0 < timeout:
            with self.lock:
                if s in self.responses:
                    return self.responses.pop(s)
            time.sleep(0.01)
        raise TimeoutError(command)

    def event(self, name, timeout=60):
        t0 = time.time()
        while time.time() - t0 < timeout:
            with self.lock:
                for e in self.events:
                    if e.get('event') == name:
                        self.events.remove(e)
                        return e
            time.sleep(0.01)
        raise TimeoutError(name)


failures = []


def check(name, ok, detail=''):
    print(('ok   ' if ok else 'FAIL ') + name + ((' -- ' + str(detail)) if not ok and detail != '' else ''))
    if not ok:
        failures.append(name)


def local_names(s, frame):
    sc = s.request('scopes', {'frameId': frame['id']})
    names = []
    for scope in sc['body']['scopes']:
        if scope.get('name', '').lower().startswith('local'):
            v = s.request('variables', {'variablesReference': scope['variablesReference']})
            names += [x['name'] for x in v['body']['variables']]
    return names


def top(s, thread):
    st = s.request('stackTrace', {'threadId': thread, 'startFrame': 0, 'levels': 20})
    return st['body']['stackFrames']


def main():
    for p in (DAP, PROGRAM):
        if not os.path.exists(p):
            print('missing', p, '-- build rdil-dap and debugger-lines (--profile rdbg) first')
            return 2
    args = []
    if '--trace' in sys.argv:
        args = ['--trace', sys.argv[sys.argv.index('--trace') + 1]]
    s = Session(args)
    init = s.request('initialize', {'clientID': 'rdil-test', 'adapterID': 'rdil', 'linesStartAt1': True, 'columnsStartAt1': True, 'pathFormat': 'path'})
    check('initialize answered', init.get('success'), init)
    launch_seq = s.send('launch', {'program': PROGRAM, 'cwd': os.path.dirname(PROGRAM), 'stopOnEntry': False})
    s.event('initialized')
    bp = s.request('setBreakpoints', {'source': {'path': KINDS}, 'breakpoints': [{'line': 51}, {'line': 23}, {'line': 2}]})
    bps = bp['body']['breakpoints']
    check('breakpoints on .dil lines are verified', len(bps) == 3 and bps[0]['verified'] and bps[1]['verified'], bps)
    check('...and said back in .dil lines', [b.get('line') for b in bps[:2]] == [51, 23], bps)
    check('a comment line has no statement', not bps[2]['verified'], bps[2])
    s.request('configurationDone')
    stop = s.event('stopped', 120)
    thread = stop['body']['threadId']
    frames = top(s, thread)
    f0 = frames[0]
    check('stopped on a .dil line', f0['source']['path'].lower().endswith('kinds.dil') and f0['line'] in (51, 23), f0)
    first_line = f0['line']
    if first_line == 51:
        check('the frame is named in DIL terms', 'onCompleted' in f0['name'], f0['name'])
        s.request('next', {'threadId': thread})
        s.event('stopped')
        f0 = top(s, thread)[0]
        check('next goes to the next DIL statement', f0['line'] == 52, f0)
        s.request('continue', {'threadId': thread})
        stop = s.event('stopped', 60)
        f0 = top(s, thread)[0]
    check('stopped in sum() at line 23', f0['line'] == 23 and f0['source']['path'].lower().endswith('kinds.dil'), f0)
    check('the function is named sum()', f0['name'].startswith('sum()'), f0['name'])
    names = local_names(s, f0)
    check('a parameter by its DIL name', 'n' in names and 'p_n' not in names, names[:8])
    ev = s.request('evaluate', {'expression': 'n', 'frameId': f0['id'], 'context': 'watch'})
    check('an expression in DIL names evaluates', ev.get('success') and ev['body']['result'].strip() == '1', ev)
    s.request('next', {'threadId': thread})
    s.event('stopped')
    f0 = top(s, thread)[0]
    check('next from line 23 is line 24 (the for)', f0['line'] == 24, f0)
    names = local_names(s, f0)
    check('a local by its DIL name, once declared', 's' in names and 'l0_s' not in names, names[:8])
    s.request('next', {'threadId': thread})
    s.event('stopped')
    f0 = top(s, thread)[0]
    check('...then line 25 (its body)', f0['line'] == 25, f0)
    s.request('disconnect', {'terminateDebuggee': True})
    try:
        s.p.wait(20)
    except Exception:
        s.p.kill()
    print('\n%d failure(s)' % len(failures))
    return 1 if failures else 0


if __name__ == '__main__':
    sys.exit(main())
