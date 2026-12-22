"""R18 (D79): a DIL guide copied into docs and adapted as far as rules can go.

The .dil language is rdil's too, so a guide's prose and its .dil examples carry over. This
copies a document and rewrites what is mechanical -- the toolkit's name, the compiler's, the
test framework's, the links between the docs -- and marks each block a person has to write
again for rdil (C++, CMake, a `native` body, the build commands) with an HTML comment
`<!-- rdil-port: ... -->` above it. `--report` lists what is still marked.

    python tools/docs/adapt.py <DIL doc> <rdil doc>        # copy and adapt (refuses to overwrite)
    python tools/docs/adapt.py --report docs           # what is still to port, per file
    python tools/docs/adapt.py --force <DIL doc> <rdil doc> # overwrite
"""

import os
import re
import sys

MARK = "<!-- rdil-port:"

# prose: (pattern, replacement), applied outside code fences and inline code
PROSE = [
    (r"\bDIL Test\b", "rdil Test"),
    (r"\bdilc\b", "rdilc"),
    (r"\bDIL's\b", "rdil's"),
    (r"\bDIL\b", "rdil"),
    (r"\bnative C\+\+", "native Rust"),
    (r"\bthe app's C\+\+", "the app's Rust"),
    (r"\bC\+\+ backend\b", "Rust backend"),
]

# links and paths, everywhere outside code fences
LINKS = [
    ("../dil/README.md", "REFERENCE.md"),
    ("dil/README.md", "docs/REFERENCE.md"),
    ("dil/controls/", "controls/"),
]

# `dil/<folder>` named in prose -> rdil's crate or folder (`dil/net` is `rdil-net`)
FOLDERS = {
    "runtime": "rdil-ui", "compiler": "rdilc", "controls": "controls", "support": "rdil-ui",
    "platform": "rdil-ui", "app": "rdil", "cmake": "rdilc::build", "preview": "preview",
    "debug": "debugger", "dyn": "rdil-ui's dynamic, rdil-dyn", "test": "rdil-test",
}
CRATES = {"net", "json", "sql", "zip", "xml", "doc", "crypto", "secret", "bt", "audio", "notify", "work",
          "alarm", "push", "keepalive", "media", "tray", "process", "render", "text", "image", "color",
          "ocr", "video", "files", "autostart", "sysstats", "nowplaying", "volume", "regex", "pdfium", "wav"}


def folder(m):
    f = m.group(1)
    if f in FOLDERS:
        return "`" + FOLDERS[f] + "`"
    if f in CRATES:
        return f"`rdil-{f}`"
    return m.group(0)


# fenced blocks a person writes again
PORT_LANGS = {"cpp": "C++", "c++": "C++", "c": "C", "h": "C++", "cmake": "CMake", "cmd": "a build command", "bat": "a build command"}
SHELL_LANGS = {"powershell", "ps1", "pwsh", "bash", "sh", "console", "shell"}
SHELL_WORDS = re.compile(r"build-windows|build\.ps1|build\.sh|cmake|dilc|dil-install|ctest|build-all|tools[\\/]")


def adapt_prose(line):
    # inline code stays as it is: `dil::after` is an API name a person rewrites
    parts = re.split(r"(`[^`]*`)", line)
    out = []
    for p in parts:
        if p.startswith("`") and p.endswith("`") and len(p) > 1:
            out.append(p)
            continue
        for pat, rep in PROSE:
            p = re.sub(pat, rep, p)
        out.append(p)
    line = "".join(out)
    line = re.sub(r"`dil/([a-z_]+)/?`", folder, line)
    for a, b in LINKS:
        line = line.replace(a, b)
    return line


def adapt(text):
    lines = text.split("\n")
    out = []
    i = 0
    while i < len(lines):
        line = lines[i]
        m = re.match(r"^(\s*)(```+|~~~+)\s*([A-Za-z0-9+_-]*)", line)
        if not m:
            out.append(adapt_prose(line))
            i += 1
            continue
        fence, lang = m.group(2), m.group(3).lower()
        j = i + 1
        while j < len(lines) and not lines[j].lstrip().startswith(fence):
            j += 1
        block = lines[i:j + 1]
        body = "\n".join(block[1:-1])
        why = None
        if lang in PORT_LANGS:
            why = PORT_LANGS[lang]
        elif lang in SHELL_LANGS and SHELL_WORDS.search(body):
            why = "a build command"
        elif lang in ("dil", "") and re.search(r"\bnative\s*\{|\bnative\s*$|\)\s*(->\s*\w+(<[^>]*>)?\s*)?(reads\([^)]*\)\s*)?native\b|dil::|ui::|std::", body):
            why = "a native body or C++ names"
        elif re.search(r"\bdil::|\bstd::|#include", body):
            why = "C++ names"
        if why:
            out.append(f"{MARK} {why} -->")
        out.extend(block)
        i = j + 1
    return "\n".join(out)


def report(root):
    total = 0
    for d, _, fs in os.walk(root):
        for f in sorted(fs):
            if not f.endswith(".md"):
                continue
            p = os.path.join(d, f)
            text = open(p, encoding="utf-8").read()
            n = text.count(MARK)
            inline = len(re.findall(r"`[^`]*\b(dil::|ui::|std::|dilc|CMakeLists)[^`]*`", text))
            if n or inline:
                print(f"{n:4} blocks {inline:4} inline  {os.path.relpath(p, root)}")
            total += n
    print(f"{total} blocks marked")


def main():
    args = sys.argv[1:]
    if args and args[0] == "--folders":
        # the folder names only, on docs already adapted
        for p in args[1:]:
            t = open(p, encoding="utf-8").read()
            open(p, "w", encoding="utf-8", newline="\n").write(re.sub(r"`dil/([a-z_]+)/?`", folder, t))
        return
    if args and args[0] == "--report":
        report(args[1] if len(args) > 1 else "docs")
        return
    force = "--force" in args
    args = [a for a in args if a != "--force"]
    src, dst = args
    if os.path.exists(dst) and not force:
        sys.exit(f"{dst} exists (--force to overwrite)")
    text = open(src, encoding="utf-8").read()
    os.makedirs(os.path.dirname(os.path.abspath(dst)), exist_ok=True)
    open(dst, "w", encoding="utf-8", newline="\n").write(adapt(text))
    print(f"{dst}: {adapt(text).count(MARK)} blocks to port")


if __name__ == "__main__":
    main()
