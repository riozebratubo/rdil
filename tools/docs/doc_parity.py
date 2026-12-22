"""D88: the README and guide sections ticked by running their examples against DIL's.

    python tools/docs/doc_parity.py extract     # screens + list for screen-parity
    python tools/docs/doc_parity.py report      # results -> rows (after doc_parity.ps1)

Each row of FEATURE_PARITY.md's "dil/README.md sections" and "Guides (docs/)" tables is a
section of DIL's docs with its rdil twin (docs/REFERENCE.md, docs/...). In each pair of
sections the ```dil examples are paired (in order when both have as many, else by
how alike their text is). An example that is a whole screen -- or the inside of one, which
doc_examples.py wraps in `DocExample : Item { }` the same way -- becomes a screen for
tools/screen-parity: rdil's block as `<id>.dil` (Rust bodies, for rdilc) and DIL's as its
twin `<id>.cxx.dil` (C++ bodies, for dilc). screen-parity compiles each with both compilers
against the controls (material), drives both headless through the same scripts of frames,
property writes, taps and keys, and compares the item frames and draw lists.

A block is left out (and says why in the report) when it is marked `fragment`, needs files
or options of its own (`as=`, `rdilc=`, a .req/.qry/.nav, an import), or has no partner on
the other side. A section whose examples all ran equal is ticked by them; a section with
none that could run names the rdil test that covers it, from tools/docs/doc_tests.txt.

Writes build/doc-parity/: screens/<id>.dil (+ .cxx.dil), list.txt (for gen.py --list),
blocks.json (which section each id is from, and what was left out).
"""
import difflib
import json
import os
import re
import sys

RUST = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
REPO = os.environ.get("DIL_ROOT") or os.path.join(os.path.dirname(RUST), "dil")   # DIL's checkout
OUT = os.path.join(RUST, "build", "doc-parity")
FEATURES = os.path.join(RUST, "FEATURE_PARITY.md")

DECLARES = re.compile(r"^\s*(?:\w+\s*:\s*[\w.]+\s*\{|struct\s+\w+|enum\s+\w+|global\s+\w+|native\s*\{|native\s+(?:type|object|element|struct)\s)", re.M)
COMP = re.compile(r"^(\w+)\s*:\s*[\w.]+\s*\{", re.M)

# DIL's guide folder -> rdil's, where the names differ
GUIDE_DIRS = {"dil_controls": "controls"}


def blocks(text):
    """(kind, flags, body) of every fenced block, in order."""
    out = []
    lines = text.split("\n")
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
        body = "\n".join(l[indent:] if len(l) >= indent and not l[:indent].strip() else l.lstrip() for l in lines[i + 1:j])
        out.append((kind, flags, body))
        i = j + 1
    return out


def split_sections(text, levels):
    """{heading path: text} by ## (and ### when levels == 3), outside code; a ## with ###
    under it keeps the text before its first ###."""
    out = {}
    order = []
    h2 = None
    cur = None
    buf = []
    in_code = False

    def flush():
        if cur is not None:
            out[cur] = "\n".join(buf)
            order.append(cur)

    for line in text.split("\n"):
        if line.lstrip().startswith("```"):
            in_code = not in_code
        if not in_code and line.startswith("## "):
            flush()
            h2 = line[3:].strip()
            cur, buf = h2, []
            continue
        if not in_code and levels == 3 and line.startswith("### ") and h2 is not None:
            flush()
            cur, buf = h2 + " / " + line[4:].strip(), []
            continue
        buf.append(line)
    flush()
    return out, order


def rows():
    """(table, key, rdil cell) of the README and guide rows."""
    table = None
    out = []
    for line in open(FEATURES, encoding="utf-8").read().split("\n"):
        if line.startswith("## "):
            table = line[3:].strip()
            continue
        if not line.startswith("| ") or line.startswith("|---") or table not in ("dil/README.md sections", "Guides (docs/)"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if cells[0] in ("section", "chapter"):
            continue
        out.append((table, cells[0], cells[1]))
    return out


def runnable(kind, flags, body):
    """None when the block can be a screen, else why not."""
    if kind != "dil":
        return "not a .dil block"
    if "fragment" in flags:
        return "a fragment"
    if any(f.startswith(("as=", "rdilc=")) or f in ("requests", "queries") for f in flags):
        return "needs files or options of its own"
    if re.search(r'^\s*import\s+"', body, re.M):
        return "imports another file"
    if not body.strip():
        return "empty"
    if re.search(r"^\s*\w+\s*:\s*TestCase\s*\{", body, re.M):
        return "a TestCase (run by the test framework, not as a screen)"
    return None


def as_screen(body):
    """The block as a file: as it is when it declares, else inside DocExample : Item."""
    if DECLARES.search(body):
        return body
    return "DocExample : Item {\n" + "\n".join("    " + l if l.strip() else "" for l in body.split("\n")) + "\n}\n"


def pair(a, b):
    """Index pairs of a's and b's blocks: in order when as many, else the most alike."""
    if len(a) == len(b):
        return list(zip(range(len(a)), range(len(b))))
    out, used = [], set()
    for i, x in enumerate(a):
        best, score = None, 0.6
        for j, y in enumerate(b):
            if j in used:
                continue
            s = difflib.SequenceMatcher(None, x, y).quick_ratio()
            if s > score:
                best, score = j, s
        if best is not None:
            used.add(best)
            out.append((i, best))
    return out


def docs_for(table, key, cell):
    """(DIL file, its section, rdil file, its section) for a row, None when it has no twin."""
    if table == "dil/README.md sections":
        rd = re.search(r"(?:docs/REFERENCE|README)\.md § (.+?)(?: \(|$)", cell)
        name = rd.group(1).strip() if rd else key.split(" / ")[-1]
        return os.path.join(REPO, "dil", "README.md"), key, os.path.join(RUST, "docs", "REFERENCE.md"), name
    path, _, chap = key.partition(" / ")
    parts = path.split("/")
    if len(parts) > 2:
        parts[1] = GUIDE_DIRS.get(parts[1], parts[1])
    twin = os.path.join(RUST, *parts)
    if not os.path.exists(twin):
        return None
    return os.path.join(REPO, path), chap, twin, chap


_cache = {}


def sections_of(path, levels):
    k = (path, levels)
    if k not in _cache:
        _cache[k] = split_sections(open(path, encoding="utf-8").read(), levels)
    return _cache[k]


def section_text(path, name, levels, index_hint=None):
    if not name:   # a whole guide file
        return open(path, encoding="utf-8").read()
    secs, order = sections_of(path, levels)
    if name in secs:
        return secs[name]
    # (a heading rdil's adaptation renamed: the last part, then the same place)
    last = name.split(" / ")[-1]
    for k in order:
        if k.split(" / ")[-1] == last:
            return secs[k]
    if index_hint is not None and index_hint < len(order):
        return secs[order[index_hint]]
    return None


def extract():
    screens = os.path.join(OUT, "screens")
    os.makedirs(screens, exist_ok=True)
    for n in os.listdir(screens):
        os.remove(os.path.join(screens, n))
    info = {}
    listed = []
    # what the C++ runner could not link (doc_parity.ps1 writes it): a platform library of
    # DIL's the headless runner does not link (net, audio, inbound, tray, process, pdf)
    nolink = {}
    nl = os.path.join(OUT, "nolink.txt")
    if os.path.exists(nl):
        for line in open(nl, encoding="utf-8").read().split("\n"):
            if line.strip():
                sid, _, cls = line.strip().partition(" ")
                nolink.setdefault(sid, set()).add(cls)
    for table, key, cell in rows():
        d = docs_for(table, key, cell)
        row = info.setdefault(key, {"table": table, "ids": [], "left": []})
        if not d:
            row["left"].append("no rdil twin of the document")
            continue
        dil_doc, dil_sec, rd_doc, rd_sec = d
        levels = 3 if table == "dil/README.md sections" else 2
        # (the same place in rdil's document, for a heading renamed there)
        hint = None
        if dil_sec:
            _, o = sections_of(dil_doc, levels)
            hint = o.index(dil_sec) if dil_sec in o else None
        a = section_text(dil_doc, dil_sec, levels)
        b = section_text(rd_doc, rd_sec, levels, hint)
        if a is None or b is None:
            row["left"].append("section not found on the %s side" % ("DIL" if a is None else "rdil"))
            continue
        # (dil only: other blocks are source code)
        kinds = ("dil",)
        ab = [x for x in blocks(a) if x[0] in kinds]
        bb = [x for x in blocks(b) if x[0] in kinds]
        for i, j in pair([x[2] for x in ab], [x[2] for x in bb]):
            why = runnable(*bb[j]) or runnable(*ab[i])
            if why:
                row["left"].append(why)
                continue
            n = len(info) * 1000 + len(row["ids"]) + len([w for w in row["left"] if w.startswith("uses ")])
            sid = "doc%06d" % n
            if sid in nolink:
                row["left"].append("uses %s (a platform library the headless runner does not link)" % ", ".join(sorted(nolink[sid])))
                continue
            rd_text, dil_text = as_screen(bb[j][2]), as_screen(ab[i][2])
            # an example that calls the app's own code shows the shape, not a program
            if re.search(r'#include\s+"(?!dil/)', dil_text) or "crate::" in rd_text:
                row["left"].append("calls the app's own code (a header or module the page shows beside it)")
                continue
            if not COMP.search(rd_text):
                row["left"].append("declares no component (a struct, enum or global only)")
                continue
            # (rdil's pages say "rdil" where DIL's say "DIL": the same words in both programs)
            def same_words(m):
                lit = m.group(0)
                other = re.sub(r"\bDIL\b", "rdil", lit)
                return other if other != lit and other in rd_text else lit
            dil_text = re.sub(r'"(?:[^"\\\n]|\\.)*"', same_words, dil_text)
            with open(os.path.join(screens, sid + ".dil"), "w", encoding="utf-8", newline="\n") as f:
                f.write(rd_text)
            if dil_text != rd_text:
                with open(os.path.join(screens, sid + ".cxx.dil"), "w", encoding="utf-8", newline="\n") as f:
                    f.write(dil_text)
            row["ids"].append(sid)
            listed.append(os.path.relpath(os.path.join(screens, sid + ".dil"), REPO).replace("\\", "/"))
        unpaired = (len(ab) + len(bb)) - 2 * len(pair([x[2] for x in ab], [x[2] for x in bb]))
        if unpaired:
            row["left"].append("%d block(s) with no partner on the other side" % unpaired)
    with open(os.path.join(OUT, "list.txt"), "w", newline="\n") as f:
        f.write("\n".join(listed) + "\n")
    with open(os.path.join(OUT, "blocks.json"), "w", encoding="utf-8") as f:
        json.dump(info, f, indent=1)
    with_ids = sum(1 for r in info.values() if r["ids"])
    print("%d rows, %d with screens, %d screens" % (len(info), with_ids, len(listed)))


def run(cpp_exe, rs_exe):
    """Both runners, one process a script (DIL's globals -- a Theme an example wrote, a
    toast it showed -- are the process's, while each rdil screen starts with a context of
    its own), the list handed over as bytes. Writes run/dil.txt and run/rdil.txt."""
    import subprocess
    work = os.path.join(OUT, "run")
    groups = {}
    for line in open(os.path.join(work, "list.txt"), encoding="utf-8").read().split("\n"):
        if line.strip():
            groups.setdefault(line.split(" ")[0], []).append(line)
    outs = {"dil": [], "rdil": []}
    # (one process a script, even: a Theme one script of an example wrote stays in DIL's
    # process for the next)
    for stem, lines in [(l.split(" ")[0], [l]) for ls in groups.values() for l in ls]:
        data = ("\n".join(lines) + "\n").encode("utf-8")
        for side, exe in (("dil", cpp_exe), ("rdil", rs_exe)):
            try:
                r = subprocess.run([exe], input=data, capture_output=True, timeout=300)
                got = r.stdout.decode("utf-8", "replace").replace("\r", "").split("\n")
            except subprocess.TimeoutExpired:
                got = []
            got = [g for g in got if g.strip()]
            # a runner that died part of the way: what it did not answer is "missing"
            answered = {g.split(" ")[1] for g in got if " " in g}
            got += ["%s %s missing" % (stem, l.split(" ", 1)[1]) for l in lines if l.split(" ", 1)[1] not in answered]
            outs[side] += got
    for side in outs:
        with open(os.path.join(work, side + ".txt"), "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(outs[side]) + "\n")


def results():
    """{screen id: "same" | "differ" | "not compiled: <why>"} from the last doc_parity.ps1 run."""
    run = os.path.join(OUT, "run")
    out = {}
    for line in open(os.path.join(run, "gen.txt"), encoding="utf-8", errors="replace").read().split("\n"):
        m = re.match(r"^not yet: (\S+?): (.*)$", line.strip())
        if m:
            out[os.path.basename(m.group(1))[:-4]] = "not compiled: " + m.group(2)[:300]
    a = [l.rstrip("\n") for l in open(os.path.join(run, "dil.txt"), encoding="utf-8", errors="replace")]
    b = [l.rstrip("\n") for l in open(os.path.join(run, "rdil.txt"), encoding="utf-8", errors="replace")]
    for i in range(max(len(a), len(b))):
        x = a[i] if i < len(a) else ""
        y = b[i] if i < len(b) else ""
        stem = (x or y).split(" ")[0]
        if not stem:
            continue
        if x != y:
            out[stem] = "differ"
        else:
            out.setdefault(stem, "same")
    return out


def write_rows(info, res):
    """FEATURE_PARITY.md's README and guide rows, from this run: a row that was done stays
    done; a partial one becomes done when its examples all ran the same on both sides, or,
    with none to run, when the tests that exercise what it names are found (tests_for)."""
    index = suites()
    lines = open(FEATURES, encoding="utf-8").read().split("\n")
    table = None
    counts = {"done": 0, "partial": 0}
    for i, line in enumerate(lines):
        if line.startswith("## "):
            table = line[3:].strip()
            continue
        if table not in ("dil/README.md sections", "Guides (docs/)") or not line.startswith("| ") or line.startswith("|---"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) != 3 or cells[0] in ("section", "chapter"):
            continue
        key, cell, status = cells
        # (a done row stays; so does a partial one whose reason was written by hand -- owed
        # checks on a device or another platform, which no example run closes)
        if status != "partial":
            continue
        where = re.sub(r" \(.*\)$", "", cell)
        r = info.get(key, {"ids": [], "left": []})
        ids = r["ids"]
        # an example DIL's own compiler rejects is a fragment on DIL's side too: not a program
        ids = [x for x in ids if not res.get(x, "").startswith("not compiled: dilc:")]
        if ids:
            same = [x for x in ids if res.get(x) == "same"]
            bad = [x for x in ids if res.get(x) != "same"]
            if not bad:
                cell, status = "%s (its %d example%s run on both sides and drawn the same: tools/docs/doc_parity.ps1)" % (where, len(ids), "" if len(ids) == 1 else "s"), "done"
            else:
                cell = "%s (%d of %d examples drawn the same; differ: %s)" % (where, len(same), len(ids), ", ".join("%s %s" % (x, res.get(x, "not run").split(":")[0]) for x in bad))
        else:
            d = docs_for(table, key, "| " + cell)
            text = None
            if d:
                levels = 3 if table == "dil/README.md sections" else 2
                # (a heading rdil's adaptation renamed: the same place in rdil's document)
                hint = None
                if d[1]:
                    _, order = sections_of(d[0], levels)
                    hint = order.index(d[1]) if d[1] in order else None
                text = section_text(d[2], d[3], levels, hint)
            if text is None:
                cell = "%s (no rdil twin of the section)" % where
            else:
                ok, su, why = tests_for(key, text, index)
                if ok:
                    cell, status = "%s (no example to run; what it names is exercised by %s: tools/docs/doc_parity.py)" % (where, ", ".join(su)), "done"
                else:
                    cell = "%s (no example to run; %s)" % (where, why)
        counts[status] += 1
        lines[i] = "| %s | %s | %s |" % (key, cell.replace("|", "\\|"), status)
    open(FEATURES, "w", encoding="utf-8", newline="\n").write("\n".join(lines))
    print("rows written:", counts)


def report(write=False):
    info = json.load(open(os.path.join(OUT, "blocks.json"), encoding="utf-8"))
    res = results()
    if write:
        write_rows(info, res)
    tally = {}
    for key, r in info.items():
        for sid in r["ids"]:
            v = res.get(sid, "not run")
            k = v.split(":")[0]
            tally[k] = tally.get(k, 0) + 1
    print("screens:", tally)
    for key, r in info.items():
        bad = [(sid, res.get(sid, "not run")) for sid in r["ids"] if res.get(sid) != "same"]
        for sid, v in bad:
            print("%s  %s  %s" % (sid, key, v[:160]))


# ---------------------------------------------------------------------------------------
# Sections with no runnable example: the rdil tests that exercise what they name
# ---------------------------------------------------------------------------------------

TEST_ROOTS = ["tests", "rdilc/tests", "dil2rdil/tests", "apps"]
TEST_EXT = (".dil", ".rs", ".py", ".ps1", ".sh", ".req", ".qry", ".nav")
# code spans too common to tell one test from another
COMMON = {"true", "false", "int", "real", "bool", "string", "color", "list", "var", "let", "for", "if", "else",
          "return", "property", "function", "native", "import", "Item", "Rectangle", "Text", "id", "width",
          "height", "x", "y", "parent", "text", "fill", "rdil", "dil", "DIL", "cx", "self", "c", "Cx", "dp", "px"}


def suites():
    """{suite name: set of identifiers its files hold}: each folder under tests/, each crate's
    tests/ file, rdilc's and dil2rdil's tests, each app's tests."""
    out = {}
    def take(name, path):
        words = out.setdefault(name, set())
        for root, dirs, files in os.walk(path):
            dirs[:] = [d for d in dirs if d not in ("target", "build", "out", "node_modules")]
            for fn in files:
                if fn.endswith(TEST_EXT):
                    try:
                        words.update(re.findall(r"[A-Za-z_][A-Za-z0-9_.]*", open(os.path.join(root, fn), encoding="utf-8", errors="replace").read()))
                    except OSError:
                        pass
    for d in sorted(os.listdir(os.path.join(RUST, "tests"))):
        full = os.path.join(RUST, "tests", d)
        if os.path.isdir(full):
            take("tests/" + d, full)
    crates = os.path.join(RUST, "crates")
    for c in sorted(os.listdir(crates)):
        t = os.path.join(crates, c, "tests")
        if os.path.isdir(t):
            for fn in sorted(os.listdir(t)):
                if fn.endswith(".rs"):
                    take("crates/%s/tests/%s" % (c, fn), os.path.join(t, fn))
    for extra in ("rdilc/tests", "dil2rdil/tests"):
        if os.path.isdir(os.path.join(RUST, extra)):
            take(extra, os.path.join(RUST, extra))
    apps = os.path.join(RUST, "apps")
    for a in sorted(os.listdir(apps)):
        for sub in ("tests", "core/tests", "app/tests"):
            t = os.path.join(apps, a, sub)
            if os.path.isdir(t):
                take("apps/%s/%s" % (a, sub), t)
    return out


def named_in(text):
    """The identifiers a section's prose names in code spans (outside its code blocks)."""
    prose = re.sub(r"```.*?```", "", text, flags=re.S)
    ids = set()
    for span in re.findall(r"`([^`\n]+)`", prose):
        for w in re.findall(r"[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*", span):
            if len(w) >= 3 and w not in COMMON:
                ids.add(w)
    return ids


def covering(ids, index):
    """The suites that hold the most of `ids`: [(suite, how many)], best first."""
    if not ids:
        return []
    scored = []
    for name, words in index.items():
        n = sum(1 for w in ids if w in words or w.split(".")[-1] in words)
        if n:
            scored.append((n, name))
    scored.sort(key=lambda x: (-x[0], x[1]))
    return [(name, n) for n, name in scored]


def subject(key):
    """The names a section's heading is about: its CamelCase words and dotted names (PathView,
    TableView, Dil.callLater); none for a heading in plain words."""
    head = key.split(" / ")[-1]
    return {w for w in re.findall(r"[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_]\w*)*", head) if re.search(r"[a-z][A-Z]|^[A-Z][a-z]+[A-Z]|\.", w) or w in ("Timer", "Loader", "Behavior", "Connections", "Binding", "Component", "Canvas", "Shape", "Settings", "Image", "Video", "Clipboard", "Toasts", "Window", "Windows")}


def tests_for(key, text, index):
    """(done, suites, why): the suites that exercise what a section with no runnable example
    names. Done when each suite named holds the heading's subject, and the three together
    hold at least 60 % of the names its prose gives in code spans (at least one)."""
    ids = named_in(text)
    if not ids:
        return False, [], "names nothing in code to look for"
    subj = subject(key)
    cands = [(name, n) for name, n in covering(ids, index) if all(w in index[name] or w.split(".")[-1] in index[name] for w in subj)]
    top = cands[:3]
    held = {w for w in ids for name, _ in top if w in index[name] or w.split(".")[-1] in index[name]}
    share = len(held) / len(ids)
    ok = bool(top) and share >= 0.6
    why = "%d of the %d names it gives are in %s" % (len(held), len(ids), ", ".join(n for n, _ in top) if top else "no suite that names %s" % ", ".join(sorted(subj)))
    return ok, [n for n, _ in top], why


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else "extract"
    if cmd == "extract":
        extract()
    elif cmd == "report":
        report("--write" in sys.argv)
    elif cmd == "run":
        run(sys.argv[2], sys.argv[3])
    else:
        raise SystemExit(__doc__)
