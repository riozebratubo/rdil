#!/usr/bin/env python3
"""Writes crates/rdil-text/src/tables/regex_props.rs: the Unicode 16.0 property sets a
regular expression's \\p{...} names. The port of DIL's
tests/text-strings/gen_regex_props.py, checked against dil/runtime/dil_regex_props_tables.h.

    python tools/unicode/gen_regex_props.py

What JavaScript's \\p{...} takes and nothing more: General_Category (every value under
every alias, the groups as unions), Script and Script_Extensions (every alias), and
ECMA-262's binary properties under their long and short names. Each set is its ranges as
a byte stream (per range: the gap from the one before and the length less one, as
little-endian base-128 varints) in one array.
"""
import ucd

V = "16.0.0"
MAXCP = 0x10FFFF
L = lambda name: ucd.lines(V, name)


def normalize(ranges):
    out = []
    for lo, hi in sorted(ranges):
        if out and lo <= out[-1][1] + 1:
            if hi > out[-1][1]:
                out[-1] = (out[-1][0], hi)
        else:
            out.append((lo, hi))
    return out


def complement(ranges):
    out, nxt = [], 0
    for lo, hi in normalize(ranges):
        if lo > nxt:
            out.append((nxt, lo - 1))
        nxt = hi + 1
    if nxt <= MAXCP:
        out.append((nxt, MAXCP))
    return out


def intersect(a, b):
    a, b = normalize(a), normalize(b)
    out, i, j = [], 0, 0
    while i < len(a) and j < len(b):
        lo, hi = max(a[i][0], b[j][0]), min(a[i][1], b[j][1])
        if lo <= hi:
            out.append((lo, hi))
        if a[i][1] < b[j][1]:
            i += 1
        else:
            j += 1
    return out


def subtract(a, b):
    return normalize(intersect(a, complement(b)))


BINARY = [
    "ASCII", "ASCII_Hex_Digit", "Alphabetic", "Any", "Assigned", "Bidi_Control",
    "Bidi_Mirrored", "Case_Ignorable", "Cased", "Changes_When_Casefolded",
    "Changes_When_Casemapped", "Changes_When_Lowercased", "Changes_When_NFKC_Casefolded",
    "Changes_When_Titlecased", "Changes_When_Uppercased", "Dash",
    "Default_Ignorable_Code_Point", "Deprecated", "Diacritic", "Emoji", "Emoji_Component",
    "Emoji_Modifier", "Emoji_Modifier_Base", "Emoji_Presentation", "Extended_Pictographic",
    "Extender", "Grapheme_Base", "Grapheme_Extend", "Hex_Digit", "IDS_Binary_Operator",
    "IDS_Trinary_Operator", "ID_Continue", "ID_Start", "Ideographic", "Join_Control",
    "Logical_Order_Exception", "Lowercase", "Math", "Noncharacter_Code_Point",
    "Pattern_Syntax", "Pattern_White_Space", "Quotation_Mark", "Radical",
    "Regional_Indicator", "Sentence_Terminal", "Soft_Dotted", "Terminal_Punctuation",
    "Unified_Ideograph", "Uppercase", "Variation_Selector", "White_Space", "XID_Continue",
    "XID_Start",
]
GROUPS = {
    "L": ["Lu", "Ll", "Lt", "Lm", "Lo"], "LC": ["Lu", "Ll", "Lt"],
    "M": ["Mn", "Mc", "Me"], "N": ["Nd", "Nl", "No"],
    "P": ["Pc", "Pd", "Ps", "Pe", "Pi", "Pf", "Po"], "S": ["Sm", "Sc", "Sk", "So"],
    "Z": ["Zs", "Zl", "Zp"], "C": ["Cc", "Cf", "Cs", "Co", "Cn"],
}

gc = {}
for f in L("DerivedGeneralCategory.txt"):
    gc.setdefault(f[1], []).append(ucd.cp_range(f[0]))
gc = {k: normalize(v) for k, v in gc.items()}
base = sorted(gc.keys())
assert len(base) == 30, base

sc = {}
for f in L("Scripts.txt"):
    sc.setdefault(f[1], []).append(ucd.cp_range(f[0]))
sc = {k: normalize(v) for k, v in sc.items()}

val_alias = {}
for f in L("PropertyValueAliases.txt"):
    if f[0] in ("gc", "sc"):
        names = [n for n in f[1:] if n]
        val_alias[(f[0], names[1])] = names
prop_alias = {}
for f in L("PropertyAliases.txt"):
    names = [n for n in f if n]
    prop_alias[names[1]] = names

listed, scx_extra, short_to_long = [], {}, {}
for (kind, long), names in val_alias.items():
    if kind == "sc":
        short_to_long[names[0]] = long
for f in L("ScriptExtensions.txt"):
    r = ucd.cp_range(f[0])
    listed.append(r)
    for s in f[1].split():
        scx_extra.setdefault(short_to_long[s], []).append(r)
scx = {}
for name, ranges in sc.items():
    scx[name] = normalize(subtract(ranges, listed) + scx_extra.get(name, []))
for name, ranges in scx_extra.items():
    if name not in scx:
        scx[name] = normalize(ranges)

binary = {}
for name in ("PropList.txt", "DerivedCoreProperties.txt", "DerivedBinaryProperties.txt",
             "DerivedNormalizationProps.txt", "emoji-data.txt"):
    for f in L(name):
        binary.setdefault(f[1], []).append(ucd.cp_range(f[0]))
binary["ASCII"] = [(0, 0x7F)]
binary["Any"] = [(0, MAXCP)]
binary["Assigned"] = complement(gc["Cn"])
for name in BINARY:
    assert name in binary, name
    binary[name] = normalize(binary[name])

sets = []


def add(ranges):
    sets.append(ranges)
    return len(sets) - 1


gc_set = {k: add(gc[k]) for k in base}
sc_set = {k: add(v) for k, v in sorted(sc.items())}
scx_set = {k: add(v) for k, v in sorted(scx.items())}
bin_set = {k: add(binary[k]) for k in BINARY}

data = bytearray()
offsets = []


def varint(v):
    while True:
        b = v & 0x7F
        v >>= 7
        if v:
            data.append(b | 0x80)
        else:
            data.append(b)
            return


for ranges in sets:
    offsets.append((len(data), len(ranges)))
    prev = -1
    for lo, hi in ranges:
        varint(lo - prev - 1)
        varint(hi - lo)
        prev = hi

gc_names = {}
for (kind, long), names in val_alias.items():
    if kind != "gc":
        continue
    mask = 0
    for m in GROUPS.get(names[0], [names[0]]):
        mask |= 1 << base.index(m)
    for n in names:
        gc_names[n] = mask
sc_names = {}
for (kind, long), names in val_alias.items():
    if kind != "sc" or (long not in sc_set and long not in scx_set):
        continue
    for n in names:
        sc_names[n] = long
bin_names = {}
for name in BINARY:
    for n in prop_alias.get(name, [name]):
        bin_names[n] = name
    bin_names[name] = name

gcn = sorted(gc_names)
scn = sorted(sc_names)
bnn = sorted(bin_names)
body = [
    "/// %d sets, %d bytes: per range the gap from the one before and its length less" % (len(sets), len(data)),
    "/// one, as little-endian base-128 varints.",
    "pub static DATA: [u8; %d] = [" % len(data),
] + ucd.rows(list(data), 24, lambda b: "%d," % b) + [
    "];",
    "",
    "/// (offset into DATA, number of ranges) per set.",
    "pub static SETS: [(u32, u32); %d] = [" % len(offsets),
] + ucd.rows(offsets, 8, lambda o: "(%d, %d)," % o) + [
    "];",
    "",
    "/// The two-letter General_Category sets, in this order: bit i of a gc name's mask is",
    "/// GC_SET[i].",
    "pub static GC_SET: [u16; %d] = [%s];" % (len(base), ", ".join(str(gc_set[k]) for k in base)),
    "",
    "/// A General_Category value under any alias, and its mask of two-letter categories.",
    "pub static GC_NAMES: [(&str, u32); %d] = [" % len(gcn),
] + ["    (\"%s\", 0x%08X)," % (n, gc_names[n]) for n in gcn] + [
    "];",
    "",
    "/// A Script value under any alias: its Script set and its Script_Extensions set",
    "/// (0xFFFF where it has none).",
    "pub static SC_NAMES: [(&str, u16, u16); %d] = [" % len(scn),
] + ["    (\"%s\", %d, %d)," % (n, sc_set.get(sc_names[n], 0xFFFF), scx_set.get(sc_names[n], 0xFFFF)) for n in scn] + [
    "];",
    "",
    "/// A binary property under its long or short name, and its set.",
    "pub static BIN_NAMES: [(&str, u16); %d] = [" % len(bnn),
] + ["    (\"%s\", %d)," % (n, bin_set[bin_names[n]]) for n in bnn] + ["];"]

out = ucd.rust_file("regex_props", [
    "Generated by tools/unicode/gen_regex_props.py from Unicode %s's UCD. Do not edit." % V,
    "The property sets a regular expression's \\p{...} names. The same data as DIL's",
    "dil/runtime/dil_regex_props_tables.h (the script checks it).",
], body)
print("wrote", out)

H = "dil/runtime/dil_regex_props_tables.h"
ucd.check_against_dil(H, [
    ("kData", list(data)),
    ("kSets", [x for o in offsets for x in o]),
    ("kGcSet", [gc_set[k] for k in base]),
])
ucd.check_strings(H, [("kGcNames", gcn), ("kScNames", scn), ("kBinNames", bnn)])
for name, ours in (
    ("kGcNames", [gc_names[n] for n in gcn]),
    ("kScNames", [x for n in scn for x in (sc_set.get(sc_names[n], 0xFFFF), scx_set.get(sc_names[n], 0xFFFF))]),
    ("kBinNames", [bin_set[bin_names[n]] for n in bnn]),
):
    theirs = ucd.numbers_without_strings(H, name)
    print(("same   " if theirs == ours else "DIFFERS") + " %s %s numbers (%d)" % (H, name, len(theirs)))
    if theirs != ours:
        raise SystemExit(1)
