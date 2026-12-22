#!/usr/bin/env python3
"""The final hashes of both runners for a feed of scripts, plain and with SCREEN_DETAIL,
for a difference that trace.py does not show.

    python hashes.py <screen> <sNNNN> [<sNNNN> ...]
"""
import os
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
screen = sys.argv[1]
feed = "".join("%s %s\n" % (screen, os.path.join(here, "out", "scripts", screen, n + ".txt")) for n in sys.argv[2:]).encode()
exes = (("dil", os.path.join(here, "out", "cpp", "Release", "screen_run.exe")),
        ("rdil", os.path.normpath(os.path.join(here, "..", "..", "target", "screen-parity", "release", "screen_run.exe"))))
for detail in (False, True):
    env = dict(os.environ)
    env.pop("SCREEN_DETAIL", None)
    if detail:
        env["SCREEN_DETAIL"] = "1"
    for who, exe in exes:
        p = subprocess.run([exe], input=feed, capture_output=True, env=env)
        out = p.stdout.decode("utf-8", "replace").replace("\r", "").strip().split("\n")
        print("detail" if detail else "plain ", who.ljust(4), "exit", p.returncode, " | ".join(l.split(" R ")[-1] for l in out))
