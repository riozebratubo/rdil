#!/usr/bin/env python3
"""dilc vs rdilc, the front end (R2's differential check).

Runs both compilers over every .dil file in the repo (outside rdil and build/) and
compares what they say, byte for byte (DECISIONS.md D14), and how they exit.

    python tools/rdilc-diff/parse_diff.py [--mode parse] [--limit N] [paths...]

--mode schema: both `--dump-schema` outputs (sema's property tables and find_spec).
--mode parse: dilc's `--registry` run (lex + parse, no imports, no sema) against
rdilc's `--parse --native-cxx`.
--mode load: both `--dump-load` (dil_dump_load.cpp / dump_load.rs): the File the loader
made, imports, controls and merged bases included, before sema. `--style s` (material);
`--opts "--no-tips --module audio"` adds switches; `--stage <pass>` runs sema up to that
pass first (both compilers' --dump-stage; the names are dil_sema.cpp's kStages), and
`--sema` adds both --dump-sema sections: what the checker decided (DECISIONS.md D14).
--mode req: every .req, both `--dump-req` (the blocks once `use` is resolved, or the
diagnostics that stopped it).
--mode qry: every .qry, both `--dump-qry` (resolved, checked against the schema in SQLite);
`--opts "--sqlite android"` checks against Android 9's SQLite instead; `--with-siblings`
passes every other .qry of the file's folder as `--with`, as an app's build does.

Writes tools/rdilc-diff/out/<mode>.txt: a summary, then each file that differs with
both outputs. Exit 0 when every file agrees.
"""
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.abspath(os.path.join(HERE, "..", ".."))
REPO = os.environ.get("DIL_ROOT") or os.path.join(os.path.dirname(RUST), "dil")   # DIL's checkout
DILC = os.path.join(REPO, "build", "dilc", "bin", "dilc.exe")
RDILC = os.path.join(RUST, "target", "debug", "rdilc.exe")
OUT = os.path.join(HERE, "out")

# What a C++ word in a dilc message becomes in rdilc's (D14's one table). Applied to
# dilc's output before comparing. Empty until a message needs it.
CXX_WORDS = []


def files(roots, ext=".dil"):
    skip = {os.path.join(REPO, "rust"), os.path.join(REPO, "build"), os.path.join(REPO, ".git")}
    for root in roots:
        if os.path.isfile(root):
            yield root
            continue
        for d, dirs, names in os.walk(root):
            dirs[:] = sorted(x for x in dirs if os.path.join(d, x) not in skip and x != "node_modules")
            for n in sorted(names):
                if n.endswith(ext):
                    yield os.path.join(d, n)


def run(cmd):
    p = subprocess.run(cmd, cwd=REPO, capture_output=True)
    text = (p.stdout + p.stderr).decode("utf-8", "replace").replace("\r\n", "\n")
    # fxc's messages name the temp file it read, made of the process id and the clock
    # (compile_hlsl): the one part of a run's output no two runs share.
    text = re.sub(r"dilc-hlsl[\\/]fx\d+_\d+_\d+", "dilc-hlsl/fx#", text)
    return p.returncode, text


def main():
    args = sys.argv[1:]
    mode = "parse"
    style = "material"
    extra = []
    stage = None
    sema = False
    siblings = False
    limit = None
    roots = []
    i = 0
    while i < len(args):
        if args[i] == "--mode":
            mode = args[i + 1]
            i += 2
        elif args[i] == "--stage":
            stage = args[i + 1]
            i += 2
        elif args[i] == "--sema":
            sema = True
            i += 1
        elif args[i] == "--with-siblings":
            siblings = True
            i += 1
        elif args[i] == "--opts":
            extra += args[i + 1].split()
            i += 2
        elif args[i] == "--style":
            style = args[i + 1]
            i += 2
        elif args[i] == "--limit":
            limit = int(args[i + 1])
            i += 2
        else:
            roots.append(os.path.abspath(args[i]))
            i += 1
    roots = roots or [REPO]
    scratch = os.path.join(OUT, "registry.cpp")
    os.makedirs(OUT, exist_ok=True)

    # --mode schema: `--dump-schema` of both, once (every element kind's properties, what
    # sema's tables and find_spec answer)
    if mode == "schema":
        a = run([DILC, "--dump-schema"])
        b = run([RDILC, "--dump-schema"])
        same = a == b
        summary = "schema: %d lines, %s" % (a[1].count("\n"), "identical" if same else "DIFFERENT")
        with open(os.path.join(OUT, "schema.txt"), "w", encoding="utf-8", newline="\n") as f:
            f.write(summary + "\n" + ("" if same else "--- dilc\n" + a[1] + "--- rdilc\n" + b[1]))
        print(summary)
        sys.exit(0 if same else 1)

    same = differ = 0
    report = []
    for n, path in enumerate(files(roots, {"req": ".req", "qry": ".qry"}.get(mode, ".dil"))):
        if limit is not None and n >= limit:
            break
        rel = os.path.relpath(path, REPO).replace(os.sep, "/")
        if mode == "parse":
            a = run([DILC, "--registry", scratch, rel])
            b = run([RDILC, "--parse", "--native-cxx", rel])
        elif mode == "load":
            opts = ["--controls", "dil/controls", "--style", style] + extra + (["--dump-stage", stage] if stage else []) + (["--dump-sema"] if sema else [])
            a = run([DILC, "--dump-load", rel] + opts)
            b = run([RDILC, "--dump-load", "--native-cxx", rel] + opts)
        elif mode == "qry":
            w = []
            if siblings:
                d = os.path.dirname(path)
                for n in sorted(os.listdir(d)):
                    o = os.path.join(d, n)
                    if n.endswith(".qry") and o != path:
                        w += ["--with", os.path.relpath(o, REPO).replace(os.sep, "/")]
            a = run([DILC, "--dump-qry", rel] + w + extra)
            b = run([RDILC, "--dump-qry", "--native-cxx", rel] + w + extra)
        elif mode == "req":
            a = run([DILC, "--dump-req", rel])
            b = run([RDILC, "--dump-req", "--native-cxx", rel])
        else:
            sys.exit("unknown mode " + mode)
        want = a[1]
        for cxx, rust in CXX_WORDS:
            want = want.replace(cxx, rust)
        if a[0] == b[0] and want == b[1]:
            same += 1
            continue
        differ += 1
        report.append("==== %s (dilc %d, rdilc %d)\n--- dilc\n%s--- rdilc\n%s" % (rel, a[0], b[0], want, b[1]))
    summary = "%s: %d files, %d agree, %d differ" % (mode, same + differ, same, differ)
    with open(os.path.join(OUT, mode + ".txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write(summary + "\n\n" + "\n".join(report))
    print(summary)
    print("details:", os.path.join(OUT, mode + ".txt"))
    sys.exit(0 if differ == 0 else 1)


if __name__ == "__main__":
    main()
