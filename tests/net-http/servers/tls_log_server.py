#!/usr/bin/env python3
"""A TLS server that writes down every byte it is sent after the
handshake -- the witness for "a wrong pin is refused before a header leaves".

    python tests/net-http/tls_log_server.py --port 18443 --cert c.pem --key k.pem --log out.log

Each connection appends one line to --log: "conn <n> bytes <count> <first 60
bytes, escaped>", written when the client goes. A client that dropped the
connection after the handshake without sending anything logs "bytes 0". A
request that does arrive is answered 200 "pinned ok".
"""
import argparse
import os
import socket
import ssl
import sys
import threading
import time

LOCK = threading.Lock()
COUNT = [0]


def serve(raw, ctx, log):
    with LOCK:
        COUNT[0] += 1
        n = COUNT[0]
    got = b''
    try:
        s = ctx.wrap_socket(raw, server_side=True)
    except (ssl.SSLError, OSError) as e:
        with open(log, 'a') as f:
            f.write('conn %d handshake-failed %s\n' % (n, type(e).__name__))
        return
    try:
        s.settimeout(5)
        while b'\r\n\r\n' not in got:
            d = s.recv(65536)
            if not d:
                break
            got += d
        # The body too, before answering: closing with bytes unread would
        # reset the connection under the client (a 12030 on Windows).
        if b'\r\n\r\n' in got:
            head, _, rest = got.partition(b'\r\n\r\n')
            length = 0
            for line in head.split(b'\r\n'):
                if line.lower().startswith(b'content-length:'):
                    length = int(line.split(b':', 1)[1].strip())
            while len(rest) < length:
                d = s.recv(65536)
                if not d:
                    break
                rest += d
                got += d
        if got:
            s.sendall(b'HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\npinned ok')
    except (ssl.SSLError, OSError):
        pass
    finally:
        with open(log, 'a') as f:
            f.write('conn %d bytes %d %r\n' % (n, len(got), got[:60]))
        try:
            s.close()
        except OSError:
            pass


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--port', type=int, required=True)
    ap.add_argument('--cert', required=True)
    ap.add_argument('--key', required=True)
    ap.add_argument('--log', required=True)
    ap.add_argument('--seconds', type=int, default=120)
    a = ap.parse_args()
    if os.path.exists(a.log):
        os.remove(a.log)
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(a.cert, a.key)
    ls = socket.socket()
    ls.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    ls.bind(('127.0.0.1', a.port))
    ls.listen(16)

    def loop():
        while True:
            c, _ = ls.accept()
            threading.Thread(target=serve, args=(c, ctx, a.log), daemon=True).start()
    threading.Thread(target=loop, daemon=True).start()
    print('ready', flush=True)
    time.sleep(a.seconds)


if __name__ == '__main__':
    sys.exit(main())
