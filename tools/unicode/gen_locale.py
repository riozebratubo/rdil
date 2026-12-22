#!/usr/bin/env python3
"""rdil's locale tables from Unicode CLDR (cldr-json): the port of DIL's
tests/text-layout/gen_locale.py, writing Rust, checked against DIL's generated
dil/runtime/locale/dil_loc_<tag>.cpp and dil_date_relative_builtin.inc.

    python tools/unicode/gen_locale.py

One module per locale (crates/rdil-text/src/tables/loc/<tag>.rs): separators, grouping,
native digits, month and weekday names, am/pm, date and time patterns, first day of the
week, relative-time phrases and the cardinal plural rule that picks among them. And
tables/relative_builtin.rs: the relative time of DIL's six built-in date languages.

The JSON is cached in tools/unicode/cldr/json/<commit>/ (gitignored). The data is read at
the cldr-json commits DIL's tables were made from, which the check against DIL's files pins
down: DIL generated the number and calendar tables on 2026-10-04, when cldr-json main was
CLDR 48.2.3, and added the relative-time phrases and plural rules on 2026-11-03, at CLDR
49.0.0, its generator re-reading the rest from its cache. CLDR_REF=<commit> reads
everything at one commit instead (to move to a newer CLDR on purpose).
"""
import json
import os
import re
import sys
import urllib.request

import ucd

HERE = os.path.dirname(os.path.abspath(__file__))
CACHE = os.path.join(HERE, "cldr", "json")
LOC_DIR = os.path.join(ucd.TABLES, "loc")
CLDR_48_2_3 = "91c267402229"   # cldr-json main on 2026-10-04: DIL's numbers and calendars
CLDR_49_0_0 = "7d2b9cb11cec"   # cldr-json main on 2026-11-03: DIL's relative time and plurals
CLDR_REF = os.environ.get("CLDR_REF", "")


def ref_for(rel):
    if CLDR_REF:
        return CLDR_REF
    if "dateFields" in rel or "plurals" in rel:
        return CLDR_49_0_0
    return CLDR_48_2_3


DIL_LOC = "dil/runtime/locale"

LOCALES = [
    "ar", "ar-EG", "ar-SA", "bg", "bn", "ca", "cs", "da", "de", "de-AT", "de-CH", "el", "en", "en-AU", "en-GB", "en-IN",
    "es", "es-MX", "et", "fa", "fi", "fil", "fr", "fr-CA", "fr-CH", "he", "hi", "hr", "hu", "id", "it", "mr", "ne",
    "ja", "ko", "lt", "lv", "ms", "nb", "nl", "pl", "pt", "pt-PT", "ro", "ru", "sk", "sl", "sr", "sv",
    "sw", "ta", "te", "th", "tr", "uk", "ur", "vi", "zh", "zh-Hant",
]


def fetch(rel, name):
    ref = ref_for(rel)
    d = os.path.join(CACHE, ref)
    path = os.path.join(d, name)
    if not os.path.exists(path):
        os.makedirs(d, exist_ok=True)
        url = "https://raw.githubusercontent.com/unicode-org/cldr-json/%s/cldr-json/%s" % (ref, rel)
        req = urllib.request.Request(url, headers={"User-Agent": "rdil-table-generator"})
        print("fetch", rel, file=sys.stderr)
        with urllib.request.urlopen(req, timeout=60) as r:
            data = r.read()
        with open(path, "wb") as f:
            f.write(data)
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def rs(s):
    """A Rust string literal."""
    out = []
    for ch in s:
        if ch == "\\":
            out.append("\\\\")
        elif ch == '"':
            out.append('\\"')
        elif ord(ch) < 0x20:
            out.append("\\u{%x}" % ord(ch))
        else:
            out.append(ch)
    return '"' + "".join(out) + '"'


def opt(s):
    return "None" if s is None else "Some(%s)" % rs(s)


def arr(items):
    return "[" + ", ".join(rs(i) for i in items) + "]"


def ldml_to_pattern(p):
    out = []
    i = 0
    while i < len(p):
        c = p[i]
        if c == "'":
            j = i + 1
            lit = ""
            if j < len(p) and p[j] == "'":
                out.append("''")
                i += 2
                continue
            while j < len(p):
                if p[j] == "'":
                    if j + 1 < len(p) and p[j + 1] == "'":
                        lit += "''"
                        j += 2
                        continue
                    break
                lit += p[j]
                j += 1
            out.append("'" + lit + "'")
            i = j + 1
            continue
        if not c.isalpha():
            out.append(c)
            i += 1
            continue
        n = 1
        while i + n < len(p) and p[i + n] == c:
            n += 1
        i += n
        if c == "y":
            out.append("yy" if n == 2 else "yyyy")
        elif c in "ML":
            out.append("M" * min(n, 4) if n < 5 else "MMMM")
        elif c == "E":
            out.append("dddd" if n == 4 else "ddd")
        elif c in "ce":
            out.append("dddd" if n >= 4 else "ddd" if n == 3 else "d")
        elif c == "d":
            out.append("d" * min(n, 2))
        elif c in "hK":
            out.append("h" * min(n, 2))
        elif c in "Hk":
            out.append("H" * min(n, 2))
        elif c == "m":
            out.append("m" * min(n, 2))
        elif c == "s":
            out.append("s" * min(n, 2))
        elif c in "aBb":
            out.append("AP")
        else:
            out.append("\x00")
    s = "".join(out)
    s = re.sub(r"\s*\x00\s*", " ", s).strip()
    s = re.sub(r"\s{2,}", " ", s)
    return s


def grouping(pattern):
    body = pattern.split(";")[0].split(".")[0]
    parts = body.split(",")
    if len(parts) < 2:
        return 0, 0
    primary = len(parts[-1])
    secondary = len(parts[-2]) if len(parts) > 2 else primary
    return primary, secondary


def first_day(tag, week, subtags):
    parts = tag.split("-")
    region = None
    for p in parts[1:]:
        if len(p) == 2 and p.isupper():
            region = p
    if region is None:
        lk = subtags["supplemental"]["likelySubtags"].get(parts[0])
        if lk:
            region = lk.split("-")[-1]
    fd = week["supplemental"]["weekData"]["firstDay"]
    names = {"sun": 0, "mon": 1, "tue": 2, "wed": 3, "thu": 4, "fri": 5, "sat": 6}
    return names[fd.get(region, fd["001"])]


REL_UNITS = ["second", "minute", "hour", "day", "week", "month", "year"]
PLURAL_CATS = ["zero", "one", "two", "few", "many", "other"]


def relative_tables(tag):
    f = fetch("cldr-dates-full/main/%s/dateFields.json" % tag, "dateFields-%s.json" % tag)
    fields = list(f["main"].values())[0]["dates"]["fields"]
    pats, words = [], []
    for u in REL_UNITS:
        d = fields[u]
        for way in ("future", "past"):
            rt = d.get("relativeTime-type-" + way, {})
            pats.append([rt.get("relativeTimePattern-count-" + c) for c in PLURAL_CATS])
        words.append([d.get("relative-type-%d" % k) for k in (-2, -1, 0, 1, 2)])
    return pats, words


def plural_rules(tag, plurals):
    table = plurals["supplemental"]["plurals-type-cardinal"]
    parts = tag.split("-")
    while parts and "-".join(parts) not in table:
        parts.pop()
    return table["-".join(parts)] if parts else table["en"]


def plural_expr(rule):
    """A CLDR plural condition over a non-negative integer n, as an expression that reads
    the same in C++ and Rust; None when it can never hold (DIL's plural_cxx)."""
    rule = rule.split("@")[0].strip()
    if not rule:
        return "true"

    def relation(r):
        m = re.match(r"^\s*([niVvwftce])\s*(?:%\s*(\d+))?\s*(!=|=)\s*(.*)$", r)
        if not m:
            raise ValueError("relation " + r)
        var, mod, op, rng = m.groups()
        items = [i.strip() for i in rng.split(",")]
        if var not in "ni":
            hit = any((int(i.split("..")[0]) <= 0 <= int(i.split("..")[1])) if ".." in i else int(i) == 0 for i in items)
            return hit if op == "=" else not hit
        x = "(n %% %s)" % mod if mod else "n"
        alts = []
        for i in items:
            if ".." in i:
                a, b = i.split("..")
                alts.append("(%s >= %s && %s <= %s)" % (x, a, x, b))
            else:
                alts.append("%s == %s" % (x, i))
        e = alts[0] if len(alts) == 1 else "(" + " || ".join(alts) + ")"
        return "!(" + e + ")" if op == "!=" else e

    ors = []
    for a in rule.split(" or "):
        terms, dead = [], False
        for r in a.split(" and "):
            v = relation(r)
            if v is False:
                dead = True
            elif v is not True:
                terms.append(v)
        if dead:
            continue
        if not terms:
            return "true"
        ors.append(terms[0] if len(terms) == 1 else "(" + " && ".join(terms) + ")")
    return " || ".join(ors) if ors else None


def plural_parts(rules):
    """(category index, expression) in DIL's order."""
    out = []
    for i, c in enumerate(PLURAL_CATS[:-1]):
        r = rules.get("pluralRule-count-" + c)
        e = plural_expr(r) if r else None
        if e:
            out.append((i, e))
    return out


def plural_rust(name, parts):
    lines = ["pub fn %s(n: i64) -> u8 {" % name]
    for i, e in parts:
        lines.append("    if %s {" % e)
        lines.append("        return %d;" % i)
        lines.append("    }")
    lines.append("    let _ = n;")
    lines.append("    5")
    lines.append("}")
    return lines


def relative_rust(ident, tag, plurals):
    pats, words = relative_tables(tag)
    out = ["pub static RELATIVE_%s: [Option<&str>; %d] = [" % (ident.upper(), len(REL_UNITS) * 12)]
    for k, row in enumerate(pats):
        out.append("    %s // %s %s" % (" ".join(opt(i) + "," for i in row), REL_UNITS[k // 2], "future" if k % 2 == 0 else "past"))
    out.append("];")
    out.append("pub static RELATIVE_WORDS_%s: [Option<&str>; %d] = [" % (ident.upper(), len(REL_UNITS) * 5))
    for k, row in enumerate(words):
        out.append("    %s // %s -2..2" % (" ".join(opt(i) + "," for i in row), REL_UNITS[k]))
    out.append("];")
    parts = plural_parts(plural_rules(tag, plurals))
    out += plural_rust("plural_%s" % ident.lower(), parts)
    return out, pats, words, parts


# ---- checking against DIL ------------------------------------------------------------

def dil_block(path, name):
    """The text between `name ... = {` and its matching brace."""
    with open(os.path.join(ucd.REPO, path), encoding="utf-8") as f:
        text = f.read()
    m = re.search(r"\b" + re.escape(name) + r"(\[[^\]]*\])?\s*=\s*\{", text)
    if not m:
        raise SystemExit("%s: no %s" % (path, name))
    depth, i = 1, m.end()
    start = i
    while depth:
        c = text[i]
        if c == '"':
            i += 1
            while text[i] != '"':
                i += 2 if text[i] == "\\" else 1
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
        i += 1
    return text[start:i - 1]


def tokens(block):
    """String literals (unescaped), nullptr, numbers and booleans, in order; identifiers
    (kRelative_de, &plural_de) and comments dropped."""
    block = re.sub(r"//[^\n]*", "", block)
    out = []
    for m in re.finditer(r'"((?:[^"\\]|\\.)*)"|\b(nullptr|true|false)\b|(?<![\w&])(-?\d+)\b', block):
        if m.group(1) is not None:
            s = m.group(1)
            s = re.sub(r"\\x([0-9a-fA-F]{2})", lambda x: chr(int(x.group(1), 16)), s)
            out.append(("s", s.replace('\\"', '"').replace("\\\\", "\\")))
        elif m.group(2):
            out.append(("k", m.group(2)))
        else:
            out.append(("n", int(m.group(3))))
    return out


def dil_plural(path, name):
    with open(os.path.join(ucd.REPO, path), encoding="utf-8") as f:
        text = f.read()
    m = re.search(r"int " + re.escape(name) + r"\(int n\)\s*\{(.*?)\n\}", text, re.S)
    return [(int(r), e) for e, r in re.findall(r"if \((.*)\) return (\d+);", m.group(1))]


BAD = []


def same(what, a, b):
    if a != b:
        BAD.append(what)
        n = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        print("DIFFERS %s at %d: DIL %r, rdil %r" % (what, n, a[n] if n < len(a) else None, b[n] if n < len(b) else None))


def rel_tokens(rows):
    return [("s", x) if x is not None else ("k", "nullptr") for row in rows for x in row]


# ---- the files -------------------------------------------------------------------------

def gen(tag, week, subtags, numsys, plurals):
    ident = re.sub(r"[^A-Za-z0-9]", "_", tag)
    mod = ident.lower()
    n = fetch("cldr-numbers-full/main/%s/numbers.json" % tag, "numbers-%s.json" % tag)
    g = fetch("cldr-dates-full/main/%s/ca-gregorian.json" % tag, "gregorian-%s.json" % tag)
    nn = list(n["main"].values())[0]["numbers"]
    ns = nn["defaultNumberingSystem"]
    sym = nn["symbols-numberSystem-" + ns]
    pat = nn["decimalFormats-numberSystem-" + ns]["standard"]
    primary, secondary = grouping(pat)
    min_grp = int(nn.get("minimumGroupingDigits", "1"))
    digits = numsys["supplemental"]["numberingSystems"][ns].get("_digits")
    latin = ns == "latn"
    cal = list(g["main"].values())[0]["dates"]["calendars"]["gregorian"]

    def names(kind, ctx, width, keys):
        d = cal[kind][ctx][width]
        return [d[str(k)] for k in keys]

    mk = range(1, 13)
    dk = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
    lists = [
        names("months", "format", "wide", mk), names("months", "stand-alone", "wide", mk),
        names("months", "format", "abbreviated", mk), names("months", "stand-alone", "abbreviated", mk),
        names("months", "stand-alone", "narrow", mk),
        names("days", "format", "wide", dk), names("days", "format", "abbreviated", dk),
        names("days", "stand-alone", "narrow", dk),
    ]
    dp = cal["dayPeriods"]["format"]["abbreviated"]
    am, pm = dp["am"], dp["pm"]
    df, tf = cal["dateFormats"], cal["timeFormats"]
    avail = cal["dateTimeFormats"]["availableFormats"]
    h24_default = "H" in re.sub(r"'[^']*'", "", tf["short"])
    pats = [ldml_to_pattern(df["full"]), ldml_to_pattern(df["short"]), ldml_to_pattern(avail.get("Hm", "HH:mm")),
            ldml_to_pattern(avail.get("hm", "h:mm a")), ldml_to_pattern(avail.get("Hms", "HH:mm:ss")),
            ldml_to_pattern(avail.get("hms", "h:mm:ss a"))]
    fd = first_day(tag, week, subtags)
    native = not (latin or not digits)

    rel, rel_pats, rel_words, parts = relative_rust(ident, tag, plurals)
    U = ident.upper()
    body = ["use crate::locale::Data;", ""] + rel + [
        "",
        "pub static DATA: Data = Data {",
        "    tag: %s," % rs(tag),
        "    decimal: %s," % rs(sym["decimal"]),
        "    group: %s," % rs(sym["group"]),
        "    minus: %s," % rs(sym["minusSign"]),
        "    percent: %s," % rs(sym["percentSign"]),
        "    digits: %s," % ("Some([%s])" % ", ".join(rs(d) for d in digits) if native else "None"),
        "    group_primary: %d," % primary,
        "    group_secondary: %d," % secondary,
        "    min_grouping: %d," % min_grp,
        "    months: %s," % arr(lists[0]),
        "    months_standalone: %s," % arr(lists[1]),
        "    months_short: %s," % arr(lists[2]),
        "    months_short_standalone: %s," % arr(lists[3]),
        "    months_narrow: %s," % arr(lists[4]),
        "    days: %s," % arr(lists[5]),
        "    days_short: %s," % arr(lists[6]),
        "    days_narrow: %s," % arr(lists[7]),
        "    am: %s," % rs(am),
        "    pm: %s," % rs(pm),
        "    date_long: %s," % rs(pats[0]),
        "    date_short: %s," % rs(pats[1]),
        "    time_short_24: %s," % rs(pats[2]),
        "    time_short_12: %s," % rs(pats[3]),
        "    time_long_24: %s," % rs(pats[4]),
        "    time_long_12: %s," % rs(pats[5]),
        "    time_24_default: %s," % ("true" if h24_default else "false"),
        "    first_day: %d," % fd,
        "    relative: &RELATIVE_%s," % U,
        "    relative_words: &RELATIVE_WORDS_%s," % U,
        "    plural: plural_%s," % ident.lower(),
        "};",
    ]
    os.makedirs(LOC_DIR, exist_ok=True)
    text = "\n".join([
        "//! Generated by tools/unicode/gen_locale.py from Unicode CLDR (cldr-json %s, %s). Do not edit." % (CLDR_48_2_3, CLDR_49_0_0) if not CLDR_REF else "//! Generated by tools/unicode/gen_locale.py from Unicode CLDR (cldr-json %s). Do not edit." % CLDR_REF,
        "//! Locale: %s. The same data as DIL's dil/runtime/locale/dil_loc_%s.cpp." % (tag, ident),
        "",
        "#![allow(unused_parens, clippy::double_parens, clippy::nonminimal_bool, clippy::manual_range_contains)]",
        "",
    ] + body) + "\n"
    with open(os.path.join(LOC_DIR, mod + ".rs"), "w", encoding="utf-8", newline="\n") as f:
        f.write(text)

    # the check: every token of DIL's kData, its relative tables, its plural rule
    path = "%s/dil_loc_%s.cpp" % (DIL_LOC, ident)
    ours = [("s", tag), ("s", sym["decimal"]), ("s", sym["group"]), ("s", sym["minusSign"]), ("s", sym["percentSign"])]
    ours += [("s", d) for d in digits] if native else [("k", "nullptr")]
    ours += [("n", primary), ("n", secondary), ("n", min_grp)]
    for l in lists:
        ours += [("s", x) for x in l]
    ours += [("s", am), ("s", pm)] + [("s", p) for p in pats]
    ours += [("k", "true" if h24_default else "false"), ("n", fd)]
    same(tag + " kData", tokens(dil_block(path, "kData")), ours)
    same(tag + " kRelative", tokens(dil_block(path, "kRelative_" + ident)), rel_tokens(rel_pats))
    same(tag + " kRelativeWords", tokens(dil_block(path, "kRelativeWords_" + ident)), rel_tokens(rel_words))
    same(tag + " plural", dil_plural(path, "plural_" + ident), parts)
    return mod


def builtin(plurals):
    lines = ["//! Generated by tools/unicode/gen_locale.py from Unicode CLDR (cldr-json %s, %s). Do not edit." % (CLDR_48_2_3, CLDR_49_0_0) if not CLDR_REF else "//! Generated by tools/unicode/gen_locale.py from Unicode CLDR (cldr-json %s). Do not edit." % CLDR_REF,
             "//! The relative-time phrases and plural rules of the six built-in date languages (en, pt, es,",
             "//! fr, de, it). The same data as DIL's dil/runtime/locale/dil_date_relative_builtin.inc.",
             "",
             "#![allow(unused_parens, clippy::double_parens, clippy::nonminimal_bool, clippy::manual_range_contains)]",
             "",
             "use crate::locale::BuiltinRelative;", ""]
    rows = []
    path = "%s/dil_date_relative_builtin.inc" % DIL_LOC
    for tag in ["en", "pt", "es", "fr", "de", "it"]:
        rel, pats, words, parts = relative_rust(tag, tag, plurals)
        lines += rel + [""]
        same("builtin " + tag + " kRelative", tokens(dil_block(path, "kRelative_" + tag)), rel_tokens(pats))
        same("builtin " + tag + " kRelativeWords", tokens(dil_block(path, "kRelativeWords_" + tag)), rel_tokens(words))
        same("builtin " + tag + " plural", dil_plural(path, "plural_" + tag), parts)
        n = fetch("cldr-numbers-full/main/%s/numbers.json" % tag, "numbers-%s.json" % tag)
        nn = list(n["main"].values())[0]["numbers"]
        group = nn["symbols-numberSystem-" + nn["defaultNumberingSystem"]]["group"]
        min_grp = int(nn.get("minimumGroupingDigits", "1"))
        rows.append((tag, group, min_grp))
    lines.append("pub static BUILTIN: [BuiltinRelative; 6] = [")
    for tag, group, min_grp in rows:
        U = tag.upper()
        lines.append("    BuiltinRelative { tag: %s, relative: &RELATIVE_%s, relative_words: &RELATIVE_WORDS_%s, plural: plural_%s, group: %s, min_grouping: %d }," % (rs(tag), U, U, tag, rs(group), min_grp))
    lines.append("];")
    with open(os.path.join(ucd.TABLES, "relative_builtin.rs"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")
    theirs = tokens(dil_block(path, "kBuiltinRelative"))
    same("builtin rows", theirs, [x for tag, g, m in rows for x in (("s", tag), ("s", g), ("n", m))])


def main():
    tags = sys.argv[1:] or LOCALES
    week = fetch("cldr-core/supplemental/weekData.json", "weekData.json")
    subtags = fetch("cldr-core/supplemental/likelySubtags.json", "likelySubtags.json")
    numsys = fetch("cldr-core/supplemental/numberingSystems.json", "numberingSystems.json")
    plurals = fetch("cldr-core/supplemental/plurals.json", "plurals.json")
    done = [gen(t, week, subtags, numsys, plurals) for t in tags]
    builtin(plurals)
    if not sys.argv[1:]:
        lines = ["//! The locales rdil has number and date tables for (tools/unicode/gen_locale.py). Each is",
                 "//! its own module: an app links the ones its `locales` lists.", ""]
        lines += ["pub mod %s;" % m for m in done]
        lines += ["", "/// Every locale: for tests and tools; an app names the ones it lists instead.",
                  "pub static ALL: [&crate::locale::Data; %d] = [%s];" % (len(done), ", ".join("&%s::DATA" % m for m in done))]
        with open(os.path.join(LOC_DIR, "mod.rs"), "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(lines) + "\n")
    print("%d locales, %d differences from DIL's files (cldr-json %s)" % (len(done), len(BAD), CLDR_REF or (CLDR_48_2_3 + " + " + CLDR_49_0_0)))
    if BAD:
        sys.exit(1)


if __name__ == "__main__":
    main()
