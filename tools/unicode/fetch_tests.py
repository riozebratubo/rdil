#!/usr/bin/env python3
"""Downloads Unicode's conformance files rdil's text suites run against, into
tools/unicode/ucd/<version>/ (gitignored): the same files and versions DIL's suites use.

    python tools/unicode/fetch_tests.py
"""
import ucd

FILES = [
    ("16.0.0", "NormalizationTest.txt"),
    ("16.0.0", "GraphemeBreakTest.txt"),
    ("17.0.0", "LineBreakTest.txt"),
    ("18.0.0", "BidiCharacterTest.txt"),
    ("18.0.0", "BidiTest.txt"),
]
for version, name in FILES:
    print(ucd.path(version, name))
