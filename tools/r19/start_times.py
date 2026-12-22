"""R19: how long an app takes from process start to its first frame drawn, DIL's and rdil's
Windows hosts alike. Each is run with DIL_TRACE_START=1 and --log, left a few seconds,
stopped by its own process id, and what its log gained read: both hosts write "first frame
drawn N ms after the app started" (and DIL's "frame N built in X ms"). No input is sent.

    python tools/r19/start_times.py <exe> [<exe>...] [--runs 5] [--wait 4]

Prints, per exe, the median and range of the first frame over the runs.
"""

import glob
import os
import re
import statistics
import subprocess
import sys
import time

FIRST = re.compile(r"first frame drawn (\d+(?:\.\d+)?) ms after the app started")


def all_logs():
    base = os.environ.get("LOCALAPPDATA", "")
    return {p: os.path.getsize(p) for p in glob.glob(os.path.join(base, "*", "logs", "*.log"))}


def one_run(exe, wait):
    before = all_logs()
    env = dict(os.environ, DIL_TRACE_START="1")
    p = subprocess.Popen([exe, "--log"], env=env)
    time.sleep(wait)
    p.kill()
    p.wait()
    for path, size in all_logs().items():
        start = before.get(path, 0)
        if size <= start:
            continue
        with open(path, "rb") as f:
            f.seek(start)
            text = f.read().decode("utf-8", "replace")
        m = FIRST.search(text)
        if m:
            return float(m.group(1))
    return None


def main(argv):
    runs, wait, exes = 5, 4.0, []
    i = 0
    while i < len(argv):
        if argv[i] == "--runs":
            runs = int(argv[i + 1]); i += 2
        elif argv[i] == "--wait":
            wait = float(argv[i + 1]); i += 2
        else:
            exes.append(os.path.abspath(argv[i])); i += 1
    for exe in exes:
        got = [v for v in (one_run(exe, wait) for _ in range(runs)) if v is not None]
        if got:
            print(f"{exe}\tfirst frame {statistics.median(got):.0f} ms (median of {len(got)}; {min(got):.0f}-{max(got):.0f})")
        else:
            print(f"{exe}\tno first frame logged")


if __name__ == "__main__":
    main(sys.argv[1:])
