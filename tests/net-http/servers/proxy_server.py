#!/usr/bin/env python3
"""An HTTP proxy that insists on being answered, and a small
origin server behind it -- what tests/net-http/proxy-test.ps1 runs the portable
HTTP/1.1 client, the CONNECT tunnel and the proxy authentication against.

    python tests/net-http/proxy_server.py --origin 18080 --proxy basic:18081 \\
        --proxy digest:18082 --proxy ntlm:18083 --proxy negotiate:18084 --proxy none:18085

Every proxy accepts the same user ("DOM\\\\alice" for NTLM, "alice" otherwise)
and password ("s3cret"), and really checks what it is sent: Basic's pair,
Digest's hash (MD5, qop=auth), and NTLM's NTLMv2 proof -- recomputed here from
MD4, HMAC-MD5 and the challenge this proxy sent on this connection. A proxy
that sees wrong credentials answers 407 again; one that sees none asks.

The origin answers:
    /echo            200, the request line, the headers and the body, as text
    /chunked         200, a chunked body
    /close           200, a body with no length, ended by closing
    /big/<n>         200, n bytes
Everything the proxies saw is appended to --log, one line per request, so the
test can ask what went over the wire.
"""
import argparse
import base64
import hashlib
import hmac
import os
import socket
import struct
import sys
import threading
import time

USER = 'alice'
PASSWORD = 's3cret'
DOMAIN = 'DOM'
REALM = 'dil-test'

LOG = None
LOG_LOCK = threading.Lock()


def log(line):
    if LOG:
        with LOG_LOCK:
            with open(LOG, 'a', encoding='utf-8') as f:
                f.write(line + '\n')


# -- MD4, which hashlib no longer promises ------------------------------------

def md4(data):
    def lrot(x, n):
        x &= 0xffffffff
        return ((x << n) | (x >> (32 - n))) & 0xffffffff
    msg = bytearray(data)
    bit_len = (8 * len(data)) & 0xffffffffffffffff
    msg.append(0x80)
    while len(msg) % 64 != 56:
        msg.append(0)
    msg += struct.pack('<Q', bit_len)
    a, b, c, d = 0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476
    for off in range(0, len(msg), 64):
        x = list(struct.unpack('<16I', msg[off:off + 64]))
        aa, bb, cc, dd = a, b, c, d
        F = lambda x_, y, z: (x_ & y) | (~x_ & z)
        G = lambda x_, y, z: (x_ & y) | (x_ & z) | (y & z)
        H = lambda x_, y, z: x_ ^ y ^ z
        for i in range(16):
            a, b, c, d = d, lrot(a + F(b, c, d) + x[i], [3, 7, 11, 19][i % 4]), b, c
        for i in range(16):
            k = [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15][i]
            a, b, c, d = d, lrot(a + G(b, c, d) + x[k] + 0x5a827999, [3, 5, 9, 13][i % 4]), b, c
        for i in range(16):
            k = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15][i]
            a, b, c, d = d, lrot(a + H(b, c, d) + x[k] + 0x6ed9eba1, [3, 9, 11, 15][i % 4]), b, c
        a, b, c, d = (a + aa) & 0xffffffff, (b + bb) & 0xffffffff, (c + cc) & 0xffffffff, (d + dd) & 0xffffffff
    return struct.pack('<4I', a, b, c, d)


def ntowf_v2(user, domain, password):
    return hmac.new(md4(password.encode('utf-16-le')), (user.upper() + domain).encode('utf-16-le'),
                    hashlib.md5).digest()


def ntlm_challenge(server8):
    # A CHALLENGE_MESSAGE with a target name and target info (domain, server,
    # and a timestamp, so the client must leave its LM response empty).
    target = DOMAIN.encode('utf-16-le')
    def av(i, v):
        return struct.pack('<HH', i, len(v)) + v
    ts = struct.pack('<Q', int((time.time() + 11644473600) * 10000000))
    info = av(2, DOMAIN.encode('utf-16-le')) + av(1, b'P\x00R\x00O\x00X\x00Y\x00') + av(7, ts) + av(0, b'')
    flags = 0x00000001 | 0x00000200 | 0x00008000 | 0x00080000 | 0x00800000 | 0x00010000 | 0x20000000 | 0x80000000
    head_len = 48
    msg = b'NTLMSSP\x00' + struct.pack('<I', 2)
    msg += struct.pack('<HHI', len(target), len(target), head_len)
    msg += struct.pack('<I', flags) + server8 + b'\x00' * 8
    msg += struct.pack('<HHI', len(info), len(info), head_len + len(target))
    return msg + target + info


def ntlm_check(auth, server8):
    """True when the AUTHENTICATE_MESSAGE proves alice's password."""
    if auth[:8] != b'NTLMSSP\x00' or struct.unpack('<I', auth[8:12])[0] != 3:
        return False, 'not a type 3'
    def field(at):
        ln, _, off = struct.unpack('<HHI', auth[at:at + 8])
        return auth[off:off + ln]
    nt = field(20)
    domain = field(28).decode('utf-16-le')
    user = field(36).decode('utf-16-le')
    if user.lower() != USER or domain.upper() != DOMAIN:
        return False, 'user %r domain %r' % (user, domain)
    if len(nt) < 24:
        return False, 'no NTLMv2 response'
    proof, temp = nt[:16], nt[16:]
    want = hmac.new(ntowf_v2(user, domain, PASSWORD), server8 + temp, hashlib.md5).digest()
    return proof == want, 'proof %s' % ('ok' if proof == want else 'wrong')


# -- Digest -------------------------------------------------------------------

def digest_params(value):
    out = {}
    rest = value.split(' ', 1)[1] if ' ' in value else ''
    i = 0
    while i < len(rest):
        while i < len(rest) and rest[i] in ' ,':
            i += 1
        eq = rest.find('=', i)
        if eq < 0:
            break
        name = rest[i:eq].strip().lower()
        i = eq + 1
        if i < len(rest) and rest[i] == '"':
            end = rest.find('"', i + 1)
            out[name] = rest[i + 1:end]
            i = end + 1
        else:
            end = rest.find(',', i)
            end = len(rest) if end < 0 else end
            out[name] = rest[i:end].strip()
            i = end
    return out


def digest_ok(value, method, nonce):
    p = digest_params(value)
    h = lambda s: hashlib.md5(s.encode()).hexdigest()
    ha1 = h('%s:%s:%s' % (p.get('username', ''), REALM, PASSWORD))
    ha2 = h('%s:%s' % (method, p.get('uri', '')))
    want = h('%s:%s:%s:%s:%s:%s' % (ha1, p.get('nonce'), p.get('nc'), p.get('cnonce'), 'auth', ha2))
    return p.get('username') == USER and p.get('nonce') == nonce and p.get('response') == want


# -- HTTP plumbing ------------------------------------------------------------

class Conn:
    def __init__(self, sock):
        self.sock = sock
        self.buf = b''

    def fill(self):
        d = self.sock.recv(65536)
        if not d:
            raise EOFError()
        self.buf += d

    def line(self):
        while b'\r\n' not in self.buf:
            self.fill()
        i = self.buf.index(b'\r\n')
        l, self.buf = self.buf[:i], self.buf[i + 2:]
        return l.decode('latin-1')

    def read(self, n):
        while len(self.buf) < n:
            self.fill()
        d, self.buf = self.buf[:n], self.buf[n:]
        return d

    def request(self):
        first = self.line()
        headers = []
        while True:
            l = self.line()
            if not l:
                break
            k, _, v = l.partition(':')
            headers.append((k.strip(), v.strip()))
        hmap = {k.lower(): v for k, v in headers}
        body = b''
        if 'content-length' in hmap:
            body = self.read(int(hmap['content-length']))
        elif 'chunked' in hmap.get('transfer-encoding', '').lower():
            while True:
                size = int(self.line().split(';')[0], 16)
                if size == 0:
                    while self.line():
                        pass
                    break
                body += self.read(size)
                self.read(2)
        return first, headers, hmap, body

    def send(self, data):
        self.sock.sendall(data)


def answer(conn, status, text, headers=(), body=b''):
    h = 'HTTP/1.1 %d %s\r\n' % (status, text)
    for k, v in headers:
        h += '%s: %s\r\n' % (k, v)
    h += 'Content-Length: %d\r\n\r\n' % len(body)
    conn.send(h.encode('latin-1') + body)


# -- the origin -----------------------------------------------------------------

def origin_serve(sock):
    c = Conn(sock)
    try:
        while True:
            first, headers, hmap, body = c.request()
            method, target, _ = first.split(' ', 2)
            path = target
            if path.startswith('/echo'):
                text = first + '\n' + ''.join('%s: %s\n' % kv for kv in headers) + '\n'
                answer(c, 200, 'OK', [('Content-Type', 'text/plain')], text.encode('latin-1') + body)
            elif path.startswith('/chunked'):
                c.send(b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n'
                       b'5\r\nhello\r\n7\r\n, chunk\r\n0\r\n\r\n')
            elif path.startswith('/close'):
                c.send(b'HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nuntil the end')
                break
            elif path.startswith('/big/'):
                n = int(path[5:])
                answer(c, 200, 'OK', [], b'x' * n)
            else:
                answer(c, 404, 'Not Found')
            if 'close' in hmap.get('connection', '').lower():
                break
    except (EOFError, ConnectionError, OSError):
        pass
    finally:
        sock.close()


# -- the proxies --------------------------------------------------------------

def upstream(host):
    # Any "*.test" name is this machine: a client that bypasses its proxy
    # for loopback addresses (WinHTTP does) cannot reach it without the proxy.
    return '127.0.0.1' if host.endswith('.test') else host


def pipe(a, b):
    try:
        while True:
            d = a.recv(65536)
            if not d:
                break
            b.sendall(d)
    except OSError:
        pass
    finally:
        try:
            b.shutdown(socket.SHUT_WR)
        except OSError:
            pass


def proxy_serve(sock, scheme, port):
    c = Conn(sock)
    server8 = os.urandom(8)
    nonce = base64.b64encode(os.urandom(12)).decode()
    ntlm_pending = False
    try:
        while True:
            first, headers, hmap, body = c.request()
            method, target, _ = first.split(' ', 2)
            given = hmap.get('proxy-authorization', '')
            ok, note = False, 'none'
            if scheme == 'none':
                ok = True
            elif scheme == 'basic':
                want = 'Basic ' + base64.b64encode(('%s:%s' % (USER, PASSWORD)).encode()).decode()
                ok = given == want
                note = 'basic ' + ('ok' if ok else ('wrong' if given else 'none'))
            elif scheme == 'digest':
                ok = given.lower().startswith('digest ') and digest_ok(given, method, nonce)
                note = 'digest ' + ('ok' if ok else ('wrong' if given else 'none'))
            elif scheme in ('ntlm', 'negotiate'):
                word = 'NTLM' if scheme == 'ntlm' else 'Negotiate'
                if given.startswith(word + ' '):
                    blob = base64.b64decode(given[len(word) + 1:])
                    kind = struct.unpack('<I', blob[8:12])[0] if len(blob) >= 12 else 0
                    if kind == 1:
                        note = scheme + ' type1'
                        log('%d %s %s %s' % (port, method, target, note))
                        chal = base64.b64encode(ntlm_challenge(server8)).decode()
                        answer(c, 407, 'Proxy Authentication Required',
                               [('Proxy-Authenticate', '%s %s' % (word, chal)),
                                ('Proxy-Connection', 'keep-alive')])
                        ntlm_pending = True
                        continue
                    if kind == 3 and ntlm_pending:
                        ok, why = ntlm_check(blob, server8)
                        note = scheme + ' type3 ' + why
                ntlm_pending = False
            log('%d %s %s %s' % (port, method, target, note))

            if not ok:
                offer = {
                    'basic': [('Proxy-Authenticate', 'Basic realm="%s"' % REALM)],
                    'digest': [('Proxy-Authenticate', 'Digest realm="%s", nonce="%s", qop="auth", algorithm=MD5' % (REALM, nonce)),
                               ('Proxy-Authenticate', 'Basic realm="%s"' % REALM)],
                    'ntlm': [('Proxy-Authenticate', 'NTLM'), ('Proxy-Authenticate', 'Basic realm="%s"' % REALM)],
                    'negotiate': [('Proxy-Authenticate', 'Negotiate')],
                }[scheme]
                answer(c, 407, 'Proxy Authentication Required', offer + [('Proxy-Connection', 'keep-alive')],
                       b'credentials, please')
                continue

            if method == 'CONNECT':
                host, _, p = target.rpartition(':')
                up = socket.create_connection((upstream(host), int(p)))
                c.send(b'HTTP/1.1 200 Connection established\r\n\r\n')
                if c.buf:
                    up.sendall(c.buf)
                t = threading.Thread(target=pipe, args=(up, sock), daemon=True)
                t.start()
                pipe(sock, up)
                t.join(5)
                up.close()
                return

            # Absolute form: to the origin, in origin form, and the answer back.
            rest = target.split('://', 1)[1]
            hostport, _, path = rest.partition('/')
            host, _, p = hostport.partition(':')
            up = socket.create_connection((upstream(host), int(p or 80)))
            fwd = '%s /%s HTTP/1.1\r\n' % (method, path)
            for k, v in headers:
                if k.lower().startswith('proxy-') or k.lower() in ('connection', 'content-length', 'transfer-encoding'):
                    continue
                fwd += '%s: %s\r\n' % (k, v)
            fwd += 'Connection: close\r\nContent-Length: %d\r\n\r\n' % len(body)
            up.sendall(fwd.encode('latin-1') + body)
            data = b''
            while True:
                d = up.recv(65536)
                if not d:
                    break
                data += d
            up.close()
            c.send(data)
            return
    except (EOFError, ConnectionError, OSError):
        pass
    finally:
        try:
            sock.close()
        except OSError:
            pass


def listen(port, handler, *args):
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(('127.0.0.1', port))
    s.listen(64)

    def loop():
        while True:
            conn, _ = s.accept()
            threading.Thread(target=handler, args=(conn,) + args, daemon=True).start()
    threading.Thread(target=loop, daemon=True).start()


def main():
    global LOG
    ap = argparse.ArgumentParser()
    ap.add_argument('--origin', type=int, required=True)
    ap.add_argument('--proxy', action='append', default=[], help='scheme:port')
    ap.add_argument('--log')
    ap.add_argument('--seconds', type=int, default=120)
    args = ap.parse_args()
    LOG = args.log
    if LOG and os.path.exists(LOG):
        os.remove(LOG)
    listen(args.origin, origin_serve)
    for spec in args.proxy:
        scheme, _, port = spec.partition(':')
        listen(int(port), proxy_serve, scheme, int(port))
    print('ready', flush=True)
    time.sleep(args.seconds)


if __name__ == '__main__':
    sys.exit(main())
