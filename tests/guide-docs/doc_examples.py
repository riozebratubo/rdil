"""The examples in rdil's guides, compiled (DIL's tests/runtime-platform/doc-examples.ps1).

    python tests/guide-docs/doc_examples.py docs/beginners/*.md docs/FROM_DIL_TO_RDIL.md
    python tests/guide-docs/doc_examples.py --no-build docs/TESTING.md    # rdilc's checks only

A ```dil block is an example, and must compile. One that is only part of a screen on
purpose -- it names ids declared elsewhere, or stands for a shape rather than a program --
says so in its fence: ```dil fragment. A fence may add rdilc's arguments: ```dil rdilc=--routes,tests/guide-docs/support/contacts.nav
(paths from rust/). ```dil as=screen.dil names the block's file (so its module is
crate::screen). A ```rust file=book.rs block is a module (`mod book;`) of the scratch apps
whose blocks name it (crate::book::), for an example whose Rust the page shows beside it. A ```req block is a .req file and a ```qry block a .qry
file; a ```dil block whose fence says `requests` (or `queries`) is checked with the last such
block above it in the same document.

A block that declares its own component (`Name : Base {`), a struct, an enum, a global or an
import is compiled as it is; anything else is the inside of a component, wrapped in one:

    DocExample : Item {
        <the block>
    }

Each is checked by `rdilc --check` (the language: names, types, what a binding may do). The
blocks whose `native` bodies are Rust are then built, together, as the files of one scratch
app (build/doc-examples/<doc>), so rustc checks the Rust in them too; a block whose names clash
with another's goes into a second app. ```rust blocks are snippets out of an app, and are not
compiled here.

Needs rdilc (target/debug/rdilc.exe, built by `cargo build -p rdilc`); the build step needs what
`build.ps1 -Platform windows` needs.
"""

import os
import re
import shutil
import subprocess
import sys

RUST = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(RUST, "build", "doc-examples")
RDILC = os.path.join(RUST, "target", "debug", "rdilc.exe" if os.name == "nt" else "rdilc")
# the controls, and the opt-in element sets an example may use (DIL's script names the same)
CONTROLS = ["--controls", os.path.join(RUST, "controls"), "--style", "material", "--module", "audio", "--module", "inbound", "--module", "tray", "--module", "dynamic", "--module", "nav", "--module", "taskbar", "--accessibility"]
DECLARES = re.compile(r"^\s*(?:\w+\s*:\s*[\w.]+\s*\{|struct\s+\w+|enum\s+\w+|global\s+\w+|import\s+\"|native\s*\{|native\s+(?:type|object|element|struct)\s)", re.M)
NAMES = re.compile(r"^\s*(?:(\w+)\s*:\s*[\w.]+\s*\{|(?:struct|enum|global)\s+(\w+))", re.M)


def blocks(path):
    """(line, kind, flags, text) of every fenced block."""
    out = []
    lines = open(path, encoding="utf-8").read().split("\n")
    i = 0
    while i < len(lines):
        m = re.match(r"^(\s*)(```+)\s*(\w*)\s*(.*)$", lines[i])
        if not m:
            i += 1
            continue
        indent, fence, kind, flags = len(m.group(1)), m.group(2), m.group(3).lower(), m.group(4).split()
        j = i + 1
        while j < len(lines) and not lines[j].strip().startswith(fence):
            j += 1
        text = "\n".join(l[indent:] if l[:indent].strip() == "" else l for l in lines[i + 1:j])
        out.append((i + 1, kind, flags, text))
        i = j + 1
    return out


def wrap(text):
    return text if DECLARES.search(text) else "DocExample : Item {\n" + "\n".join("    " + l for l in text.split("\n")) + "\n}\n"


def check(doc, build):
    name = re.sub(r"[^A-Za-z0-9]+", "_", os.path.splitext(os.path.relpath(doc, RUST))[0]).strip("_").lower()
    work = os.path.join(OUT, name)
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work)
    failed, natives = 0, []
    last = {"req": None, "qry": None}
    rust_files = []     # ```rust file=book.rs: a module of the scratch apps
    for n, (line, kind, flags, text) in enumerate(blocks(doc)):
        where = f"{os.path.relpath(doc, RUST)}:{line}"
        if kind == "rust":
            for tok in flags:
                if tok.startswith("file="):
                    rust_files.append((tok[5:], text))
            continue
        if kind in ("req", "qry"):
            f = os.path.join(work, f"e{n:03}.{kind}")
            open(f, "w", encoding="utf-8").write(text + "\n")
            last[kind] = f
            if "fragment" in flags:
                continue
            r = subprocess.run([RDILC, f, "--check"], capture_output=True, text=True)
            if r.returncode:
                failed += 1
                print(f"FAIL {where} ({kind})\n{r.stderr.strip()}\n")
            continue
        if kind != "dil" or "fragment" in flags:
            continue
        named = [t[3:] for t in flags if t.startswith("as=")]    # ```dil as=screen.dil: its file's name
        f = os.path.join(work, named[0] if named else f"e{n:03}.dil")
        open(f, "w", encoding="utf-8").write(wrap(text))
        args = [RDILC, f, "--check"] + CONTROLS
        # `rdilc=--routes,tests/x.nav`: more of rdilc's arguments (paths from the repository), as DIL's
        # controls checker takes `dilc=`
        for tok in flags:
            if tok.startswith("rdilc="):
                args += [os.path.join(RUST, a) if os.path.exists(os.path.join(RUST, a)) else a for a in tok[6:].split(",")]
        if "requests" in flags and last["req"]:
            args += ["--requests", last["req"]]
        if "queries" in flags and last["qry"]:
            args += ["--queries", last["qry"]]
        r = subprocess.run(args, capture_output=True, text=True)
        if r.returncode:
            failed += 1
            print(f"FAIL {where}\n{r.stderr.strip()}\n")
        elif re.search(r"\bnative\s*\{", text) or "bind \"" in text:
            # a native body (or a bind's Rust) is built; a block of declarations only
            # names the app's own types, which the page does not define
            natives.append((where, f, text))
    built = build_natives(work, natives, rust_files) if build and natives else 0
    print(f"{os.path.relpath(doc, RUST)}: {len(natives)} with Rust natives, {failed + built} failed")
    return failed + built


def build_natives(work, natives, rust_files=()):
    """The blocks with native bodies, as the files of scratch apps (one per set of names that
    do not clash), each built for Windows."""
    groups = []
    for where, f, text in natives:
        names = {a or b for a, b in NAMES.findall(wrap(text))}
        for g in groups:
            if not (g[0] & names):
                g[0].update(names)
                g[1].append((where, f))
                break
        else:
            groups.append((set(names), [(where, f)]))
    failed = 0
    template = os.path.join(RUST, "templates", "app")
    for k, (_, members) in enumerate(groups):
        app = os.path.join(work, f"app{k}")
        shutil.copytree(template, app)
        files = []
        for where, f in members:
            shutil.copy(f, app)
            files.append(os.path.basename(f))
        root = os.path.splitext(files[0])[0]
        comp = NAMES.search(open(f, encoding="utf-8").read())
        build_rs = open(os.path.join(app, "build.rs"), encoding="utf-8").read().replace('&["blank.dil"]', "&[" + ", ".join(f'"{x}"' for x in files) + "]")
        open(os.path.join(app, "build.rs"), "w", encoding="utf-8").write(build_rs)
        os.remove(os.path.join(app, "blank.dil"))
        first = open(os.path.join(app, files[0]), encoding="utf-8").read()
        cname = next((a for a, b in NAMES.findall(first) if a), "DocExample")
        main = open(os.path.join(app, "main.rs"), encoding="utf-8").read().replace("blank::Blank", f"{root}::{cname}")
        # a ```rust file=app.rs module goes into the apps whose blocks name it (crate::app::),
        # for it may name their types (crate::contacts_screen::Contact) in turn
        said = "".join(open(os.path.join(app, x), encoding="utf-8").read() for x in files)
        for fname, text in rust_files:
            if f"crate::{os.path.splitext(fname)[0]}::" not in said:
                continue
            open(os.path.join(app, fname), "w", encoding="utf-8").write(text + "\n")
            main = f"#[allow(dead_code, unused)]\nmod {os.path.splitext(fname)[0]};\n" + main
        open(os.path.join(app, "main.rs"), "w", encoding="utf-8").write(main)
        cargo = open(os.path.join(app, "Cargo.toml"), encoding="utf-8").read()
        cargo = cargo.replace('name = "blank"', f'name = "docex{k}"')
        cargo = cargo.replace('rdil-render = "1"\n', 'rdil-render = "1"\nrdil-net = "1"\nrdil-json = "1"\n')
        open(os.path.join(app, "Cargo.toml"), "w", encoding="utf-8").write(cargo)
        ps = ["powershell", "-NoProfile", "-Command", f"& '{os.path.join(RUST, 'build.ps1')}' -Project '{app}' -Platform windows -LocalRdil -OutDir '{os.path.relpath(os.path.join(app, "out"), RUST)}'; exit $LASTEXITCODE"]
        r = subprocess.run(ps, capture_output=True, text=True, cwd=RUST)
        said = r.stdout + r.stderr
        if r.returncode or "error[" in said:
            failed += 1
            errs = "\n".join(l for l in said.split("\n") if l.startswith("error") or l.strip().startswith("-->") or "Exception" in l)
            print(f"FAIL the natives of {', '.join(w for w, _ in members)}\n{errs[:3000]}\n")
    return failed


def main():
    args = sys.argv[1:]
    build = "--no-build" not in args
    docs = [a for a in args if not a.startswith("--")]
    if not os.path.exists(RDILC):
        sys.exit(f"{RDILC} is not built: cargo build -p rdilc")
    failed = sum(check(os.path.abspath(d), build) for d in docs)
    print(f"{len(docs)} documents, {failed} failed")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
