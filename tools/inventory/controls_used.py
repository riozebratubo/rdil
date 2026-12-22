"""Which of controls' components a test screen uses (R20's check of FEATURE_PARITY's
"Controls" rows: a row is ticked by a test, not by a reading of the code).

    python tools/inventory/controls_used.py [--rows]

For each .dil under controls: what it declares at the top level (components `Name :
Base`, `global Name`, native objects and elements), and whether a test screen reaches one:
any .dil under tests, tools/screen-parity/controls or samples/*/tests names
it as an element (`Name {`), a base (`: Name`) or a global (`Name.`), or names a control
that does, transitively (a Button reaches its style's ButtonBackground). Prints the files
reached by none (and with --rows, every reached file and the names that reached it).
"""

import pathlib
import re
import sys

RUST = pathlib.Path(__file__).resolve().parents[2]
DECL = re.compile(r"^(?:([A-Z][A-Za-z0-9_]*)\s*:\s*[A-Z][A-Za-z0-9_.]*|(?:global|native\s+(?:object|element|type))\s+([A-Z][A-Za-z0-9_]*))", re.M)


def components(path):
    text = path.read_text(encoding="utf-8", errors="replace")
    return {a or b for a, b in DECL.findall(text)}


def names_in(text, names):
    """The names `text` uses as an element, a base or a global."""
    return {n for n in names if re.search(r"(^|[^A-Za-z0-9_.])" + re.escape(n) + r"\s*(\{|\.)", text) or re.search(r":\s*" + re.escape(n) + r"\b", text)}


def test_texts():
    roots = [RUST / "tests", RUST / "tools" / "screen-parity" / "controls"]
    roots += [p for p in (RUST / "samples").glob("*/tests") if p.is_dir()]
    out = []
    for r in roots:
        for p in r.rglob("*.dil"):
            if "target" in p.parts:
                continue
            out.append(p.read_text(encoding="utf-8", errors="replace"))
    return "\n".join(out)


def main():
    rows = "--rows" in sys.argv
    files = sorted((RUST / "controls").rglob("*.dil"))
    decls = {f: components(f) for f in files}
    every = set().union(*decls.values())
    bodies = {f: f.read_text(encoding="utf-8", errors="replace") for f in files}
    reached = names_in(test_texts(), every)
    # what a reached control's own file names is reached too
    while True:
        more = set()
        for f in files:
            if decls[f] & reached:
                more |= names_in(bodies[f], every)
        if more <= reached:
            break
        reached |= more
    used, unused = [], []
    for f in files:
        names = decls[f]
        hit = sorted(names & reached)
        rel = f.relative_to(RUST).as_posix()
        (used if hit else unused).append((rel, sorted(names), hit))
    print(f"{len(used)} of {len(used) + len(unused)} control files have a component a test screen uses")
    for rel, names, _ in unused:
        print(f"  not used by a test: {rel} ({', '.join(names) or 'no component'})")
    if rows:
        for rel, _, hit in used:
            print(f"used\t{rel}\t{', '.join(hit)}")


if __name__ == "__main__":
    main()
