#!/usr/bin/env python3
"""Writes crates/rdil-text/src/tables/unicode.rs from Unicode 16.0's UCD: the port of
DIL's tests/text-strings/gen_unicode.py, same data, same packing, checked against
dil/runtime/dil_unicode_tables.h.

    python tools/unicode/gen_unicode.py

- case runs: the one-to-one upper, lower and fold mappings, as runs of (start, length,
  stride 1 or 2, delta), so "every other code point maps to the next" is one entry;
- the full mappings that are not one to one (U+00DF -> "SS", ...) from
  SpecialCasing.txt's unconditional lines;
- grapheme ranges: Grapheme_Cluster_Break, Extended_Pictographic and
  Indic_Conjunct_Break of each code point, packed in one byte. Hangul LV/LVT syllables
  are left out: the runtime works them out.
"""
import ucd

V = "16.0.0"
L = lambda name: ucd.lines(V, name)

simple_upper, simple_lower = {}, {}
for f in L("UnicodeData.txt"):
    cp = int(f[0], 16)
    if f[12]:
        simple_upper[cp] = int(f[12], 16)
    if f[13]:
        simple_lower[cp] = int(f[13], 16)

full_upper, full_lower = {}, {}
for f in L("SpecialCasing.txt"):
    if len(f) > 4 and f[4]:
        continue  # conditional: final sigma is code; the locale ones are toLocale*Case's
    cp = int(f[0], 16)
    lo = [int(x, 16) for x in f[1].split()]
    up = [int(x, 16) for x in f[3].split()]
    if lo != [cp]:
        full_lower[cp] = lo
    if up != [cp]:
        full_upper[cp] = up

fold = {}
for f in L("CaseFolding.txt"):
    if f[1] in ("C", "S"):
        fold[int(f[0], 16)] = int(f[2], 16)


def one_to_one(simple, full):
    out = {}
    for cp, to in simple.items():
        f = full.get(cp)
        if f is not None and len(f) != 1:
            continue
        out[cp] = f[0] if f is not None else to
    for cp, f in full.items():
        if len(f) == 1:
            out[cp] = f[0]
    return out


def many(full):
    return {cp: seq for cp, seq in full.items() if len(seq) > 1}


def runs(mapping):
    items = sorted(mapping.items())
    out = []
    i = 0
    while i < len(items):
        start, to = items[i]
        delta = to - start
        best = (1, 1)
        for stride in (1, 2):
            n = 1
            while (i + n < len(items) and items[i + n][0] == start + n * stride and
                   items[i + n][1] - items[i + n][0] == delta and n < 1023):
                n += 1
            if n > best[0]:
                best = (n, stride)
        n, stride = best
        out.append((start, n, stride, delta))
        i += n
    return out


def run_words(rs):
    return [(start | (n << 21) | ((1 if stride == 2 else 0) << 31), delta) for start, n, stride, delta in rs]


GBP = {"CR": 1, "LF": 2, "Control": 3, "Extend": 4, "ZWJ": 5, "Regional_Indicator": 6,
       "Prepend": 7, "SpacingMark": 8, "L": 9, "V": 10, "T": 11, "LV": 12, "LVT": 13}
PICT = 16
INCB = {"Linker": 32, "Consonant": 64, "Extend": 96}
prop = {}


def set_bits(lo, hi, bits, mask):
    for c in range(lo, hi + 1):
        prop[c] = (prop.get(c, 0) & ~mask) | bits


for f in L("GraphemeBreakProperty.txt"):
    lo, hi = ucd.cp_range(f[0])
    if f[1] in ("LV", "LVT"):
        continue
    set_bits(lo, hi, GBP[f[1]], 15)
for f in L("emoji-data.txt"):
    if f[1] == "Extended_Pictographic":
        lo, hi = ucd.cp_range(f[0])
        set_bits(lo, hi, PICT, PICT)
for f in L("DerivedCoreProperties.txt"):
    if len(f) >= 3 and f[1] == "InCB":
        lo, hi = ucd.cp_range(f[0])
        set_bits(lo, hi, INCB[f[2]], 96)

granges = []
for c in sorted(prop):
    v = prop[c]
    if v == 0:
        continue
    if granges and granges[-1][1] == c - 1 and granges[-1][2] == v:
        granges[-1][1] = c
    else:
        granges.append([c, c, v])
gwords = [(lo, hi | (v << 21)) for lo, hi, v in granges]

upper = run_words(runs(one_to_one(simple_upper, full_upper)))
lower = run_words(runs(one_to_one(simple_lower, full_lower)))
folds = run_words(runs(fold))
upper_many = sorted(many(full_upper).items())
lower_many = sorted(many(full_lower).items())


def pad3(seq):
    return seq + [0] * (3 - len(seq))


body = [
    "/// start (21 bits) | length (10 bits) << 21 | stride-is-2 << 31, and the delta.",
    "#[derive(Clone, Copy, Debug)]",
    "pub struct CaseRun(pub u32, pub i32);",
    "/// A code point and the up to three it maps to (0 = none).",
    "#[derive(Clone, Copy, Debug)]",
    "pub struct CaseMany(pub u32, pub [u32; 3]);",
    "/// lo, and hi (21 bits) | value << 21: Grapheme_Cluster_Break (low 4 bits),",
    "/// Extended_Pictographic (16), Indic_Conjunct_Break (32 Linker, 64 Consonant, 96 Extend).",
    "#[derive(Clone, Copy, Debug)]",
    "pub struct GraphemeRange(pub u32, pub u32);",
    "",
]
for name, words in (("UPPER_RUNS", upper), ("LOWER_RUNS", lower), ("FOLD_RUNS", folds)):
    body.append("pub static %s: [CaseRun; %d] = [" % (name, len(words)))
    body += ucd.rows(words, 5, lambda w: "CaseRun(0x%08X, %d)," % w)
    body += ["];", ""]
for name, items in (("UPPER_MANY", upper_many), ("LOWER_MANY", lower_many)):
    body.append("pub static %s: [CaseMany; %d] = [" % (name, len(items)))
    body += ["    CaseMany(0x%05X, [0x%05X, 0x%05X, 0x%05X])," % ((cp,) + tuple(pad3(seq))) for cp, seq in items]
    body += ["];", ""]
body.append("pub static GRAPHEME: [GraphemeRange; %d] = [" % len(gwords))
body += ucd.rows(gwords, 5, lambda w: "GraphemeRange(0x%05X, 0x%08X)," % w)
body.append("];")

out = ucd.rust_file("unicode", [
    "Generated by tools/unicode/gen_unicode.py from Unicode %s's UCD. Do not edit:" % V,
    "run the script again. The same data as DIL's dil/runtime/dil_unicode_tables.h",
    "(the script checks it).",
], ["#![allow(clippy::unreadable_literal)]", ""] + body)
print("wrote", out)

flat = lambda pairs: [x for p in pairs for x in p]
ucd.check_against_dil("dil/runtime/dil_unicode_tables.h", [
    ("kUpperRuns", flat(upper)),
    ("kLowerRuns", flat(lower)),
    ("kFoldRuns", flat(folds)),
    ("kUpperMany", [x for cp, seq in upper_many for x in [cp] + pad3(seq)]),
    ("kLowerMany", [x for cp, seq in lower_many for x in [cp] + pad3(seq)]),
    ("kGrapheme", flat(gwords)),
])
