#!/usr/bin/env python3
"""Drives `rdilc --lsp` the way an editor would and prints what it answers (rdil's copy
of zed/tools/lsp-smoke.py: the same checks on rdil's files).

    python zed/tools/lsp-smoke.py                       # the built-in checks
    python zed/tools/lsp-smoke.py path/to/file.dil      # open a file, print its diagnostics and outline
    python zed/tools/lsp-smoke.py file.dil LINE COL     # ...and complete/hover/define at that 0-based position

The binary: $RDILC, then target/{release,debug}/rdilc(.exe), the newer.
Exits non-zero if a built-in check fails.
"""
import json
import os
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.abspath(os.path.join(HERE, "..", ".."))
ROOT = RUST


def find_dilc():
    if os.environ.get("RDILC"):
        return os.environ["RDILC"]
    best, best_t = None, 0
    for prof in ("release", "debug"):
        for name in ("rdilc.exe", "rdilc"):
            p = os.path.join(RUST, "target", prof, name)
            if os.path.exists(p) and os.path.getmtime(p) > best_t:
                best, best_t = p, os.path.getmtime(p)
    return best


def uri(path):
    p = os.path.abspath(path).replace("\\", "/")
    if not p.startswith("/"):
        p = "/" + p
    return "file://" + p.replace(" ", "%20")


class Client:
    def __init__(self, exe):
        self.p = subprocess.Popen([exe, "--lsp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE)
        self.next_id = 1
        self.responses = {}
        self.notes = []
        self.lock = threading.Lock()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        out = self.p.stdout
        while True:
            length = None
            while True:
                line = out.readline()
                if not line:
                    return
                line = line.strip()
                if not line:
                    break
                if line.lower().startswith(b"content-length:"):
                    length = int(line.split(b":")[1])
            body = out.read(length)
            msg = json.loads(body.decode("utf8"))
            with self.lock:
                if "id" in msg and "method" not in msg:
                    self.responses[msg["id"]] = msg
                else:
                    self.notes.append(msg)

    def send(self, msg):
        body = json.dumps(msg).encode("utf8")
        self.p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        self.p.stdin.flush()

    def request(self, method, params, timeout=20):
        i = self.next_id
        self.next_id += 1
        self.send({"jsonrpc": "2.0", "id": i, "method": method, "params": params})
        t0 = time.time()
        while time.time() - t0 < timeout:
            with self.lock:
                if i in self.responses:
                    r = self.responses.pop(i)
                    if "error" in r:
                        raise RuntimeError(r["error"])
                    return r["result"]
            time.sleep(0.01)
        raise TimeoutError(method)

    def notify(self, method, params):
        self.send({"jsonrpc": "2.0", "method": method, "params": params})

    def diagnostics(self, u, timeout=30):
        t0 = time.time()
        while time.time() - t0 < timeout:
            with self.lock:
                for n in self.notes:
                    if n.get("method") == "textDocument/publishDiagnostics" and n["params"]["uri"].lower() == u.lower():
                        self.notes.remove(n)
                        return n["params"]["diagnostics"]
            time.sleep(0.02)
        return None

    def close(self):
        try:
            self.request("shutdown", None, 5)
            self.notify("exit", None)
        except Exception:
            pass
        try:
            self.p.wait(5)
        except Exception:
            self.p.kill()


def flat_symbols(syms, depth=0):
    for s in syms:
        yield "  " * depth + "%s (%d) line %d" % (s["name"], s["kind"], s["range"]["start"]["line"] + 1)
        yield from flat_symbols(s.get("children", []), depth + 1)


def open_file(c, path, text=None):
    if text is None:
        text = open(path, encoding="utf8").read()
    u = uri(path)
    c.notify("textDocument/didOpen", {"textDocument": {"uri": u, "languageId": "dil", "version": 1, "text": text}})
    return u


def main():
    exe = find_dilc()
    if not exe:
        print("no rdilc found: cargo build -p rdilc (in rdil's folder), or set RDILC")
        return 2
    c = Client(exe)
    init = c.request("initialize", {"processId": os.getpid(), "rootUri": uri(ROOT), "capabilities": {},
                                    "workspaceFolders": [{"uri": uri(ROOT), "name": "rust"}]})
    c.notify("initialized", {})
    print("server:", init["serverInfo"], "| capabilities:", sorted(init["capabilities"]))

    if len(sys.argv) > 1:
        path = sys.argv[1]
        u = open_file(c, path)
        d = c.diagnostics(u)
        print("diagnostics:", json.dumps(d, indent=1))
        for line in flat_symbols(c.request("textDocument/documentSymbol", {"textDocument": {"uri": u}})):
            print(line)
        if len(sys.argv) > 3:
            pos = {"line": int(sys.argv[2]), "character": int(sys.argv[3])}
            td = {"textDocument": {"uri": u}, "position": pos}
            print("hover:", json.dumps(c.request("textDocument/hover", td)))
            print("definition:", json.dumps(c.request("textDocument/definition", td)))
            items = c.request("textDocument/completion", td)["items"]
            print("completion: %d items:" % len(items), [i["label"] for i in items[:40]])
        c.close()
        return 0

    failures = []

    def check(name, ok, detail=""):
        print(("ok   " if ok else "FAIL ") + name + ((" -- " + str(detail)) if not ok and detail else ""))
        if not ok:
            failures.append(name)

    # 1. a real error, at the right place, from an unsaved buffer
    bad = os.path.join(ROOT, "zed", "tests", "bad.dil")
    u = open_file(c, bad)
    d = c.diagnostics(u)
    check("diagnostics for a property that does not exist", bool(d) and "colour" in d[0]["message"], d)
    check("...on line 3", bool(d) and d[0]["range"]["start"]["line"] == 2, d)

    # 2. the same file, fixed in the editor but not on disk
    c.notify("textDocument/didChange", {"textDocument": {"uri": u, "version": 2},
                                        "contentChanges": [{"text": open(bad, encoding="utf8").read().replace("colour", "color")}]})
    d = c.diagnostics(u)
    check("an unsaved fix clears the diagnostic", d == [], d)

    # 3. symbols and navigation on a real file
    notes = os.path.join(ROOT, "zed", "tests", "notes.dil")
    un = open_file(c, notes)
    d = c.diagnostics(un)
    check("zed/tests/notes.dil is clean", d == [], d)
    syms = list(flat_symbols(c.request("textDocument/documentSymbol", {"textDocument": {"uri": un}})))
    check("outline has the Notes component and its functions", any("Notes" in s for s in syms) and any("shown" in s for s in syms), syms[:10])

    text = open(notes, encoding="utf8").read().split("\n")
    # `app.tab` in the shown() function: definition of `tab`
    for i, line in enumerate(text):
        if "app.tab == 1" in line:
            col = line.index("app.tab") + len("app.tab") - 1
            r = c.request("textDocument/definition", {"textDocument": {"uri": un}, "position": {"line": i, "character": col}})
            check("go to definition of app.tab", bool(r) and r["range"]["start"]["line"] < i, r)
            h = c.request("textDocument/hover", {"textDocument": {"uri": un}, "position": {"line": i, "character": col}})
            check("hover shows the property's type", bool(h) and "property int tab" in h["contents"]["value"], h)
            break
    else:
        check("found app.tab in notes.dil", False)

    # 4. completion inside an element
    src = "Card : Rectangle {\n    wid\n}\n"
    p2 = os.path.join(ROOT, "zed", "tests", "complete.dil")
    u2 = open_file(c, p2, src)
    c.diagnostics(u2)
    items = c.request("textDocument/completion", {"textDocument": {"uri": u2}, "position": {"line": 1, "character": 7}})["items"]
    labels = [i["label"] for i in items]
    check("completion offers width in a Rectangle", "width" in labels and "color" in labels and "Text" in labels, labels[:20])
    src = "Card : Rectangle {\n    anchors.\n}\n"
    c.notify("textDocument/didChange", {"textDocument": {"uri": u2, "version": 2}, "contentChanges": [{"text": src}]})
    items = c.request("textDocument/completion", {"textDocument": {"uri": u2}, "position": {"line": 1, "character": 12}})["items"]
    labels = [i["label"] for i in items]
    check("completion after `anchors.`", "fill" in labels and "left" in labels, labels[:20])

    # 5. a .req and a .qry
    for rel in ("tests/req-live/req_live.req", "tests/qry-element/qry_element.qry"):
        pth = os.path.join(ROOT, *rel.split("/"))
        if not os.path.exists(pth):
            continue
        ur = open_file(c, pth)
        d = c.diagnostics(ur)
        check(rel + " has no diagnostics", d == [], d)
        s = list(flat_symbols(c.request("textDocument/documentSymbol", {"textDocument": {"uri": ur}})))
        check(rel + " has an outline", len(s) > 0, s)

    # 6. workspace symbols
    ws = c.request("workspace/symbol", {"query": "Notes"})
    check("workspace symbol finds Notes", any(x["name"] == "Notes" for x in ws), ws[:3])

    # 7. formatting: the buffer as `dilc --format` writes it
    src = "Card:Rectangle{\n  width:1+2\n  // kept\n}\n"
    p3 = os.path.join(ROOT, "zed", "tests", "format.dil")
    u3 = open_file(c, p3, src)
    edits = c.request("textDocument/formatting", {"textDocument": {"uri": u3},
                                                  "options": {"tabSize": 4, "insertSpaces": True}})
    want = "Card : Rectangle {\n    width: 1 + 2\n    // kept\n}\n"
    check("formatting rewrites the buffer canonically",
          bool(edits) and edits[0]["newText"] == want, edits)
    edits = c.request("textDocument/formatting", {"textDocument": {"uri": u3},
                                                  "options": {"tabSize": 4, "insertSpaces": True}})
    c.notify("textDocument/didChange", {"textDocument": {"uri": u3, "version": 2}, "contentChanges": [{"text": want}]})
    edits = c.request("textDocument/formatting", {"textDocument": {"uri": u3},
                                                  "options": {"tabSize": 4, "insertSpaces": True}})
    check("...and a formatted buffer needs no edit", edits == [], edits)

    c.close()
    print("\n%d failure(s)" % len(failures))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
