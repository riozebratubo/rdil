#!/usr/bin/env python3
"""Writes crates/rdil-text/tests/data/case_expected.txt: every code point whose upper
or lower case differs from itself, as Python (Unicode 16.0, full mappings) has it.
The port of DIL's tests/text-strings/gen_case_expected.py; tests/text_strings.rs
compares rdil_text::unicode::upper/lower with it one character at a time (so the
final sigma is not in play).
"""
import os
import unicodedata

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "..", "crates", "rdil-text", "tests", "data", "case_expected.txt")
assert unicodedata.unidata_version.startswith("16."), unicodedata.unidata_version
os.makedirs(os.path.dirname(OUT), exist_ok=True)
n = 0
with open(OUT, "w", encoding="ascii", newline="\n") as f:
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        ch = chr(cp)
        up, lo = ch.upper(), ch.lower()
        if up == ch and lo == ch:
            continue
        f.write("%X;%s;%s\n" % (cp, " ".join("%X" % ord(c) for c in up), " ".join("%X" % ord(c) for c in lo)))
        n += 1
print("wrote", n, "code points to", os.path.abspath(OUT))
