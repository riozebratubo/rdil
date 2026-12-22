#!/usr/bin/env python3
"""A WebSocket server for tests/net-http's suites -- no third-party
package, the framing written out here as the client's is in C++, so the two
check each other.

    python tests/net-http/ws_server.py --port 18190 --log build/net2-ws/ws.log

Paths:
    /echo        every message back, text as text and binary as binary
    /proto       picks "chat.v2" if offered, else refuses with 400
    /reject      403
    /cookie      first sends the handshake's Cookie header as a text message
    /setcookie   the 101 carries Set-Cookie: ws=1
    /close       closes at once with 4000 "bye"
    /badclose    closes with 1005, a code no close frame may carry
    /big         one binary message of 300000 bytes, in three fragments
    /ping        pings "are you there", then says "pong:<what came back>"
    /badutf8     a text frame that is not UTF-8
    /masked      a masked frame, which a server must never send
    /silent      answers the handshake, then never answers a close
Every client frame must be masked; one that is not is closed with 1002. What
happened is appended to --log, one line per event.
"""
import argparse
import base64
import hashlib
import os
import socket
import struct
import sys
import threading
import time

LOG = None
LOCK = threading.Lock()
GUID = b'258EAFA5-E914-47DA-95CA-C5AB0DC85B11'


def log(line):
    if LOG:
        with LOCK:
            with open(LOG, 'a', encoding='utf-8') as f:
                f.write(line + '\n')


class Peer:
    def __init__(self, sock):
        self.sock = sock
        self.buf = b''

    def fill(self):
        d = self.sock.recv(65536)
        if not d:
            raise EOFError()
        self.buf += d

    def take(self, n):
        while len(self.buf) < n:
            self.fill()
        d, self.buf = self.buf[:n], self.buf[n:]
        return d

    def head(self):
        while b'\r\n\r\n' not in self.buf:
            self.fill()
        i = self.buf.index(b'\r\n\r\n')
        text, self.buf = self.buf[:i].decode('latin-1'), self.buf[i + 4:]
        lines = text.split('\r\n')
        headers = {}
        for l in lines[1:]:
            k, _, v = l.partition(':')
            headers[k.strip().lower()] = v.strip()
        return lines[0], headers

    def frame(self):
        b0, b1 = self.take(2)
        fin, op = b0 & 0x80, b0 & 0x0f
        masked, n = b1 & 0x80, b1 & 0x7f
        if n == 126:
            n = struct.unpack('>H', self.take(2))[0]
        elif n == 127:
            n = struct.unpack('>Q', self.take(8))[0]
        mask = self.take(4) if masked else None
        data = bytearray(self.take(n))
        if mask:
            for i in range(len(data)):
                data[i] ^= mask[i & 3]
        return bool(fin), op, bytes(data), bool(masked)

    def send(self, op, data=b'', fin=True, mask=False):
        h = bytes([(0x80 if fin else 0) | op])
        n = len(data)
        m = 0x80 if mask else 0
        if n < 126:
            h += bytes([m | n])
        elif n < 65536:
            h += bytes([m | 126]) + struct.pack('>H', n)
        else:
            h += bytes([m | 127]) + struct.pack('>Q', n)
        if mask:
            key = os.urandom(4)
            data = bytes(b ^ key[i & 3] for i, b in enumerate(data))
            h += key
        self.sock.sendall(h + data)

    def close(self, code, reason=b''):
        self.send(0x8, struct.pack('>H', code) + reason)


def serve(sock):
    p = Peer(sock)
    path = '?'
    try:
        first, h = p.head()
        path = first.split(' ')[1]
        if h.get('upgrade', '').lower() != 'websocket' or 'sec-websocket-key' not in h:
            sock.sendall(b'HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n')
            return
        if path.startswith('/reject'):
            sock.sendall(b'HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\n\r\nforbidden')
            log('reject')
            return
        extra = ''
        if path.startswith('/proto'):
            offered = [x.strip() for x in h.get('sec-websocket-protocol', '').split(',')]
            if 'chat.v2' not in offered:
                sock.sendall(b'HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n')
                return
            extra += 'Sec-WebSocket-Protocol: chat.v2\r\n'
        if path.startswith('/setcookie'):
            extra += 'Set-Cookie: ws=1; Path=/\r\n'
        accept = base64.b64encode(hashlib.sha1(h['sec-websocket-key'].encode() + GUID).digest()).decode()
        sock.sendall(('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n'
                      'Sec-WebSocket-Accept: %s\r\n%s\r\n' % (accept, extra)).encode('latin-1'))
        log('open %s origin=%s' % (path, h.get('origin', '')))

        if path.startswith('/cookie'):
            p.send(0x1, h.get('cookie', '').encode())
        elif path.startswith('/badclose'):
            p.close(1005, b'')
        elif path.startswith('/close'):
            p.close(4000, b'bye')
        elif path.startswith('/big'):
            p.send(0x2, b'a' * 100000, fin=False)
            p.send(0x0, b'b' * 100000, fin=False)
            p.send(0x0, b'c' * 100000, fin=True)
        elif path.startswith('/ping'):
            p.send(0x9, b'are you there')
        elif path.startswith('/badutf8'):
            p.send(0x1, b'\xff\xfe not text')
        elif path.startswith('/masked'):
            p.send(0x1, b'hidden', mask=True)

        message, kind = b'', 0
        while True:
            fin, op, data, masked = p.frame()
            if not masked:
                log('unmasked frame')
                p.close(1002)
                return
            if op == 0x8:
                code = struct.unpack('>H', data[:2])[0] if len(data) >= 2 else 1005
                log('close %d %s' % (code, data[2:].decode('utf-8', 'replace')))
                if path.startswith('/silent'):
                    time.sleep(8)
                    return
                p.close(code if code != 1005 else 1000)
                return
            if op == 0x9:
                p.send(0xA, data)
                log('ping %s' % data.decode('latin-1'))
                continue
            if op == 0xA:
                log('pong %s' % data.decode('latin-1'))
                if path.startswith('/ping'):
                    p.send(0x1, b'pong:' + data)
                continue
            if op in (0x1, 0x2):
                message, kind = data, op
            else:
                message += data
            if fin:
                log('message %s %d' % ('text' if kind == 1 else 'binary', len(message)))
                if not path.startswith('/silent'):
                    p.send(kind, message)
                message = b''
    except (EOFError, ConnectionError, OSError):
        log('dropped %s' % path)
    finally:
        try:
            sock.close()
        except OSError:
            pass


def main():
    global LOG
    ap = argparse.ArgumentParser()
    ap.add_argument('--port', type=int, required=True)
    ap.add_argument('--log')
    ap.add_argument('--seconds', type=int, default=300)
    args = ap.parse_args()
    LOG = args.log
    if LOG and os.path.exists(LOG):
        os.remove(LOG)
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(('127.0.0.1', args.port))
    s.listen(64)

    def loop():
        while True:
            c, _ = s.accept()
            threading.Thread(target=serve, args=(c,), daemon=True).start()
    threading.Thread(target=loop, daemon=True).start()
    print('ready', flush=True)
    time.sleep(args.seconds)


if __name__ == '__main__':
    sys.exit(main())
