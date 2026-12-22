#!/usr/bin/env python3
"""rdil's collation tables from Unicode CLDR: the port of DIL's tests/text-layout/gen_collate.py
(the same rules, scripts and scaling), writing Rust, checked against DIL's generated C++.

    python tools/unicode/gen_collate.py

Inputs: tools/unicode/cldr/collation/ (allkeys_CLDR.txt and <lang>.xml), a copy of DIL's
pinned tests/text-layout/collation/. Outputs:
  crates/rdil-text/src/tables/collate_root.rs   the root (allkeys_CLDR.txt) trimmed to RANGES
  crates/rdil-text/src/tables/coll/<tag>.rs     a locale's tailoring, only where it changes
                                                anything; coll/mod.rs lists them
Weights are the root's scaled: primary * 256, secondary * 16, tertiary * 8.
"""
import os
import re
import sys
import unicodedata

import ucd

HERE = os.path.dirname(os.path.abspath(__file__))
CACHE = os.path.join(HERE, "cldr", "collation")
TABLES = ucd.TABLES
COLL_DIR = os.path.join(TABLES, "coll")
DIL_LOC = "dil/runtime/locale"

LOCALES = [
    'ar', 'bg', 'bn', 'ca', 'cs', 'da', 'de', 'el', 'en', 'es', 'et', 'fa', 'fi', 'fil', 'fr', 'he', 'hi',
    'hr', 'hu', 'id', 'it', 'ja', 'ko', 'lt', 'lv', 'mr', 'ms', 'nb', 'ne', 'nl', 'pl', 'pt', 'ro', 'ru',
    'sk', 'sl', 'sr', 'sv', 'sw', 'ta', 'te', 'th', 'tr', 'uk', 'ur', 'vi', 'zh',
]

RANGES = [
    (0x0000, 0x024F), (0x0250, 0x02FF), (0x0300, 0x036F), (0x0370, 0x03FF), (0x0400, 0x052F),
    (0x0590, 0x05FF), (0x0600, 0x06FF), (0x0750, 0x077F), (0x08A0, 0x08FF), (0x0900, 0x097F),
    (0x1AB0, 0x1AFF), (0x1C80, 0x1C8F), (0x1D00, 0x1DFF), (0x1E00, 0x1FFF), (0x2000, 0x206F),
    (0x2070, 0x209F), (0x20A0, 0x20CF), (0x20D0, 0x20FF), (0x2100, 0x218F), (0x2190, 0x21FF),
    (0x2200, 0x22FF), (0x2C60, 0x2C7F), (0x2DE0, 0x2DFF), (0xA640, 0xA69F), (0xA720, 0xA7FF),
    (0xA8E0, 0xA8FF), (0xAB30, 0xAB6F), (0xFB00, 0xFB4F), (0xFB50, 0xFDFF), (0xFE70, 0xFEFF),
    (0xFF00, 0xFFEF),
]


def in_ranges(cp):
    return any(a <= cp <= b for a, b in RANGES)


def read(name):
    path = os.path.join(CACHE, name)
    if not os.path.exists(path):
        return None
    with open(path, encoding="utf-8") as f:
        return f.read()


def load_root():
    table = {}
    for line in read("allkeys_CLDR.txt").splitlines():
        if not line or line[0] in "#@":
            continue
        a, b = line.split(";", 1)
        cps = tuple(int(x, 16) for x in a.split())
        table[cps] = [(int(p, 16), int(s, 16), int(t, 16))
                      for _, p, s, t in re.findall(r"\[([.*])([0-9A-F]+)\.([0-9A-F]+)\.([0-9A-F]+)\]", b)]
    return table


def implicit(cp):
    if 0x4E00 <= cp <= 0x9FFF or 0xF900 <= cp <= 0xFAFF:
        base = 0xFB40
    elif 0x3400 <= cp <= 0x4DBF or 0x20000 <= cp <= 0x2FFFF or 0x30000 <= cp <= 0x3FFFF:
        base = 0xFB80
    else:
        base = 0xFBC0
    return [(base + (cp >> 15), 0x20, 0x02), ((cp & 0x7FFF) | 0x8000, 0, 0)]


def scale(ce):
    p, s, t = ce
    return (p << 8, s << 4, t << 3)


class Weigher:
    def __init__(self, root):
        self.root = root
        self.extra = {}
        self.maxlen = max(len(k) for k in root)

    def ces(self, cps):
        out = []
        i = 0
        while i < len(cps):
            hit = None
            for n in range(min(self.maxlen, len(cps) - i), 0, -1):
                key = tuple(cps[i:i + n])
                if key in self.extra:
                    hit = (n, list(self.extra[key]))
                    break
                if key in self.root:
                    hit = (n, [scale(c) for c in self.root[key]])
                    break
            if not hit:
                hit = (1, [scale(c) for c in implicit(cps[i])])
            out += hit[1]
            i += hit[0]
        return out


def emit_root(root):
    singles = sorted(k[0] for k in root if len(k) == 1 and in_ranges(k[0]))
    contr = sorted((k for k in root if len(k) > 1 and all(in_ranges(c) for c in k)), key=lambda k: (k[0], -len(k), k))
    starts = {k[0] for k in contr}
    ces, info = [], []

    def pack(c):
        p, s, t = c
        return (p << 14) | (s << 5) | t

    for cp in singles:
        cl = root[(cp,)]
        flag = (1 << 30) if cp in starts else 0
        if len(cl) == 1:
            info.append((1 << 31) | flag | pack(cl[0]))
        else:
            info.append(flag | (len(ces) << 8) | len(cl))
            ces += cl
    missing = sorted(starts - set(singles))
    if missing:
        raise SystemExit("contraction starts without a single entry: %s" % missing[:5])
    cinfo = []
    for k in contr:
        cl = root[k]
        if len(k) > 4:
            raise SystemExit("contraction longer than 4: %s" % (k,))
        cinfo.append((k, len(ces), len(cl)))
        ces += cl
    packed = [pack(c) for c in ces]

    def contraction(e):
        k, start, n = e
        kk = list(k) + [0] * (4 - len(k))
        return "    Contraction { cps: [0x%x, 0x%x, 0x%x, 0x%x], len: %d, ce: %d, count: %d }," % (kk[0], kk[1], kk[2], kk[3], len(k), start, n)

    body = [
        "use crate::collate::Contraction;",
        "",
        "/// The characters with weights of their own, sorted.",
        "pub static CPS: [u16; %d] = [" % len(singles),
    ] + ucd.rows(singles, 12, lambda v: "0x%x," % v) + [
        "];",
        "/// Bit 31: one CE, inline in bits 0..29 (as CES packs it); else ce index << 8 | count.",
        "/// Bit 30: the character starts a contraction.",
        "pub static INFO: [u32; %d] = [" % len(info),
    ] + ucd.rows(info, 8, lambda v: "0x%x," % v) + [
        "];",
        "/// primary << 14 | secondary << 5 | tertiary",
        "pub static CES: [u32; %d] = [" % len(packed),
    ] + ucd.rows(packed, 8, lambda v: "0x%x," % v) + [
        "];",
        "pub static CONTRACTIONS: [Contraction; %d] = [" % len(cinfo),
    ] + [contraction(e) for e in cinfo] + ["];"]
    ucd.rust_file("collate_root", [
        "Generated by tools/unicode/gen_collate.py from Unicode CLDR's allkeys_CLDR.txt (the CLDR",
        "root collation). Do not edit. The same data as DIL's dil/runtime/dil_collate_root.cpp.",
        "",
        "%d characters, %d contractions, %d collation elements for the scripts the generator's" % (len(singles), len(cinfo), len(ces)),
        "RANGES lists; every other character takes UCA's implicit weights, after them.",
    ], ["#![allow(clippy::unreadable_literal)]", ""] + body)
    H = "dil/runtime/dil_collate_root.cpp"
    ucd.check_against_dil(H, [
        ("kCps", singles), ("kInfo", info), ("kCes", packed),
        ("kContractions", [x for k, s, n in cinfo for x in (list(k) + [0] * (4 - len(k))) + [len(k), s, n]]),
    ])


def rules_of(lang, typ="standard", seen=None):
    seen = seen or set()
    if (lang, typ) in seen:
        return "", {}
    seen.add((lang, typ))
    src = {"nb": "no", "nn": "no"}.get(lang, lang)
    xml = read(src + ".xml")
    if not xml:
        return "", {}
    m = None
    for c in re.finditer(r'<collation type="([\w-]+)"([^>]*)>(.*?)</collation\s*>', xml, re.S):
        if c.group(1) == typ and "alt=" not in c.group(2) and m is None:
            m = c
    if not m:
        return "", {}
    cr = re.findall(r"<cr><!\[CDATA\[(.*?)\]\]></cr>", m.group(3), re.S)
    text = cr[0] if cr else ""
    flags, out = {}, []
    for line in text.splitlines():
        line = re.sub(r"(?<![\\'])#.*$", "", line).strip()
        if not line:
            continue
        imp = re.match(r"\[import ([\w-]+)\]", line)
        if imp:
            mm = re.match(r"([a-z]+)(?:-[A-Za-z]+)?(?:-u-co-([\w]+))?", imp.group(1))
            r2, f2 = rules_of(mm.group(1), mm.group(2) or "standard", seen)
            out.append(r2)
            flags.update(f2)
            continue
        if line.startswith("[") and not line.startswith("[before"):
            depth, j = 0, 0
            for j, ch in enumerate(line):
                depth += (ch == "[") - (ch == "]")
                if depth == 0:
                    break
            name, _, val = line[1:j].partition(" ")
            flags[name] = val.strip()
            rest = line[j + 1:].strip()
            if rest:
                out.append(rest)
            continue
        out.append(line)
    return "\n".join(out), flags


def tokenize(rules):
    toks = []
    rules = rules.replace("‎", "").replace("‏", "")
    i, n = 0, len(rules)

    def read_string(i):
        s = ""
        while i < n:
            c = rules[i]
            if c.isspace():
                if s:
                    break
                i += 1
                continue
            if c in "&<=/|":
                break
            if c == "'":
                j = rules.index("'", i + 1)
                s += rules[i + 1:j] if j > i + 1 else "'"
                i = j + 1
                continue
            if c == "\\" and i + 1 < n and rules[i + 1] == "u":
                s += chr(int(rules[i + 2:i + 6], 16))
                i += 6
                continue
            if c == "\\":
                s += rules[i + 1]
                i += 2
                continue
            s += c
            i += 1
        return s, i

    while i < n:
        c = rules[i]
        if c.isspace():
            i += 1
            continue
        if c == "&":
            i += 1
            before = 0
            while i < n and rules[i].isspace():
                i += 1
            m = re.match(r"\[before ([123])\]", rules[i:])
            if m:
                before = int(m.group(1))
                i += m.end()
            if rules[i:i + 1] == "[":
                j = rules.index("]", i)
                toks.append(("&", rules[i:j + 1], "", before))
                i = j + 1
                continue
            s, i = read_string(i)
            toks.append(("&", s, "", before))
            continue
        if c in "<=":
            m = re.match(r"(<<<|<<|<|=)(\*?)", rules[i:])
            rel, star = m.group(1), m.group(2)
            i += m.end()
            s, i = read_string(i)
            exp = ""
            while i < n and rules[i].isspace():
                i += 1
            if i < n and rules[i] == "/":
                exp, i = read_string(i + 1)
            if i < n and rules[i] == "|":
                s, i = read_string(i + 1)
            if star:
                for ch in s:
                    toks.append((rel, ch, "", 0))
            else:
                toks.append((rel, s, exp, 0))
            continue
        raise SystemExit("cannot read the rules at %r" % rules[i:i + 30])
    return toks


def tailor(root, rules, flags):
    w = Weigher(root)
    used, out, cur, skipped = set(), {}, None, []
    for rel, s, exp, before in tokenize(rules):
        if rel == "&":
            if s.startswith("["):
                cur = None
                skipped.append(s)
                continue
            cur = w.ces([ord(c) for c in s])
            if before and cur:
                p, sec, ter = cur[-1]
                if before == 1:
                    cur = cur[:-1] + [(p - 128, sec, ter)]
                elif before == 2:
                    cur = cur[:-1] + [(p, sec - 8, ter)]
                else:
                    cur = cur[:-1] + [(p, sec, ter - 4)]
            continue
        if cur is None:
            skipped.append(rel + s)
            continue
        p, sec, ter = cur[-1]
        if rel == "=":
            new = list(cur)
        else:
            if rel == "<":
                cand, key = (p + 1, 0x20 << 4, 0x02 << 3), (lambda c: (c[0],))
            elif rel == "<<":
                cand, key = (p, sec + 1, 0x02 << 3), (lambda c: (c[0], c[1]))
            else:
                cand, key = (p, sec, ter + 1), (lambda c: c)
            upper = any(ch.isupper() for ch in s) and not any(ch.islower() for ch in s)
            if upper:
                cand = (cand[0], cand[1], max(cand[2], 0x08 << 3))
            elif rel != "<<<":
                cand = (cand[0], cand[1], 0x02 << 3)
            taken = {key(u) for u in used}
            while key(cand) in taken:
                cand = (cand[0] + (1 if rel == "<" else 0), cand[1] + (1 if rel == "<<" else 0),
                        cand[2] + (1 if rel == "<<<" else 0))
            new = cur[:-1] + [cand]
            used.add(cand)
        if exp:
            new = new + w.ces([ord(c) for c in exp])
        key_cps = tuple(ord(c) for c in s)
        w.extra[key_cps] = new
        cur = new
        if all(in_ranges(c) for c in key_cps):
            out[key_cps] = new
        else:
            skipped.append("(outside the scripts carried)")
    return out, skipped


SCRIPTS = {
    "Latn": [(0x41, 0x5A), (0x61, 0x7A), (0xAA, 0xAA), (0xBA, 0xBA), (0xC0, 0x24F), (0x1E00, 0x1EFF),
             (0x2C60, 0x2C7F), (0xA720, 0xA7FF), (0xAB30, 0xAB6F), (0xFF21, 0xFF3A), (0xFF41, 0xFF5A)],
    "Grek": [(0x370, 0x3FF), (0x1F00, 0x1FFF)],
    "Cyrl": [(0x400, 0x52F), (0x1C80, 0x1C8F), (0x2DE0, 0x2DFF), (0xA640, 0xA69F)],
    "Hebr": [(0x591, 0x5F4), (0xFB1D, 0xFB4F)],
    "Arab": [(0x600, 0x6FF), (0x750, 0x77F), (0x8A0, 0x8FF), (0xFB50, 0xFDFF), (0xFE70, 0xFEFF)],
    "Deva": [(0x900, 0x97F), (0xA8E0, 0xA8FF)],
}


def script_blocks(root):
    first_letter = root[(0x61,)][0][0]
    spans = {}
    for sc, ranges in SCRIPTS.items():
        lo = hi = None
        for a, b in ranges:
            for cp in range(a, b + 1):
                ces = root.get((cp,))
                if not ces or ces[0][0] < first_letter or ces[0][0] >= 0xFB00:
                    continue
                pr = ces[0][0]
                lo = pr if lo is None else min(lo, pr)
                hi = pr if hi is None else max(hi, pr)
        if lo is not None:
            spans[sc] = (lo, hi)
    return spans


def reorder_table(root, codes):
    if not codes or codes == ["others"]:
        return []
    spans = script_blocks(root)
    order = sorted(spans, key=lambda sc: spans[sc][0])
    want = [c for c in codes if c in spans] + [sc for sc in order if sc not in codes]
    at = spans[order[0]][0]
    out = []
    for sc in want:
        lo, hi = spans[sc]
        if at != lo:
            out.append(((lo << 8), (hi << 8) | 0xFF, (at - lo) << 8))
        at += hi - lo + 1
    return out


def emit_tailoring(tag, entries, flags, reorder):
    ident = re.sub(r"[^A-Za-z0-9]", "_", tag)
    forms = {}
    for cps, ces in entries.items():
        k = tuple(ord(c) for c in unicodedata.normalize("NFD", "".join(chr(c) for c in cps)))
        forms.setdefault(k, ces)
    rows, ce_rows, nums_entries, nums_ces = [], [], [], []
    n_ce = 0
    for cps in sorted(forms, key=lambda k: (k[0], -len(k), k)):
        ces = forms[cps]
        if len(cps) > 4:
            print("  %s: skips a tailored string longer than 4: %r" % (tag, cps))
            continue
        kk = list(cps) + [0] * (4 - len(cps))
        rows.append("    TailoredEntry { cps: [0x%x, 0x%x, 0x%x, 0x%x], len: %d, ce: %d, count: %d }," % (kk[0], kk[1], kk[2], kk[3], len(cps), n_ce, len(ces)))
        nums_entries += kk + [len(cps), n_ce, len(ces)]
        upper = any(chr(c).isupper() for c in cps) and not any(chr(c).islower() for c in cps)
        for p, s, t in ces:
            if (p, s, t) == ces[-1]:
                u = 1 if upper else 0
            else:
                u = 1 if (0x08 << 3) <= (t & 0xF8) <= (0x0C << 3) else 0
            ce_rows.append("    Ce { p: 0x%x, s: 0x%x, t: 0x%x, upper: %d }," % (p, s, t, u))
            nums_ces += [p, s, t, u]
        n_ce += len(ces)
    upper_first = "true" if flags.get("caseFirst") == "upper" else "false"
    body = [
        "use crate::collate::{Ce, Reorder, TailoredEntry, Tailoring};",
        "",
        "static CES: [Ce; %d] = [" % len(ce_rows),
    ] + ce_rows + [
        "];",
        "static ENTRIES: [TailoredEntry; %d] = [" % len(rows),
    ] + rows + [
        "];",
        "/// [reorder]: primaries in [lo, hi] move by delta.",
        "static REORDER: [Reorder; %d] = [" % len(reorder),
    ] + ["    Reorder { lo: 0x%x, hi: 0x%x, delta: %d }," % r for r in reorder] + [
        "];",
        "",
        "pub static TAILORING: Tailoring = Tailoring {",
        "    tag: \"%s\"," % tag,
        "    entries: &ENTRIES,",
        "    ces: &CES,",
        "    upper_first: %s," % upper_first,
        "    reorder: &REORDER,",
        "};",
    ]
    os.makedirs(COLL_DIR, exist_ok=True)
    text = "\n".join([
        "//! Generated by tools/unicode/gen_collate.py from Unicode CLDR's collation/%s.xml" % tag,
        "//! (\"standard\"). Do not edit. The same data as DIL's dil/runtime/locale/dil_coll_%s.cpp." % ident,
        "",
        "#![allow(clippy::unreadable_literal)]",
        "",
    ] + body) + "\n"
    with open(os.path.join(COLL_DIR, ident + ".rs"), "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    # DIL's file writes a placeholder row when a tailoring has no entries
    dil_entries = nums_entries or [0, 0, 0, 0, 0, 0, 0]
    dil_ces = nums_ces or [0, 0, 0, 0]
    dil_reorder = [x for r in reorder for x in r] or [0, 0, 0]
    ucd.check_against_dil("%s/dil_coll_%s.cpp" % (DIL_LOC, ident), [
        ("kCes", dil_ces), ("kEntries", dil_entries), ("kReorder", dil_reorder)])
    return len(rows), n_ce, ident


def main(argv):
    root = load_root()
    emit_root(root)
    made = []
    for lang in argv or LOCALES:
        rules, flags = rules_of(lang)
        reorder = reorder_table(root, flags.get("reorder", "").split())
        entries, skipped = tailor(root, rules, flags) if rules.strip() else ({}, [])
        if not entries and not reorder and flags.get("caseFirst") != "upper":
            print("%-4s root order (no tailoring)" % lang)
            continue
        n, nce, ident = emit_tailoring(lang, entries, flags, reorder)
        made.append(ident)
        print("%-4s %4d tailored entries, %5d CEs" % (lang, n, nce))
    if not argv:
        lines = ["//! The languages with a collation tailoring (tools/unicode/gen_collate.py); the rest",
                 "//! use the root. Each is its own module: an app links the ones it lists.", ""]
        lines += ["pub mod %s;" % m for m in made]
        lines += ["", "/// Every tailoring: for tests and tools. An app names the ones it lists instead, so it",
                  "/// links only those.",
                  "pub static ALL: [&crate::collate::Tailoring; %d] = [%s];" % (len(made), ", ".join("&%s::TAILORING" % m for m in made))]
        with open(os.path.join(COLL_DIR, "mod.rs"), "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(lines) + "\n")
        dil_list = open(os.path.join(ucd.REPO, DIL_LOC, "collations.txt"), encoding="utf-8").read().split("\n")[1:]
        dil_list = [x for x in dil_list if x]
        print(("same   " if dil_list == made else "DIFFERS") + " the list of tailored languages (%d)" % len(made))
        if dil_list != made:
            print("DIL:", dil_list, "\nrdil:", made)
            sys.exit(1)


if __name__ == "__main__":
    main(sys.argv[1:])
