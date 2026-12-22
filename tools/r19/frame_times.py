"""R19: per-frame times, DIL's and rdil's Windows hosts alike (tools/scene-graph-measure's
method). Each exe runs with DIL_FRAMES=1, DIL_FORCE_BUILD=<mode> and --log for a few
seconds, is stopped by its own process id, and the "dilframe" lines its log gained are read:
both hosts write "built N (X ms ..." and "phases per build: build B = input .. layout ..
paint .. end ..". No input is sent.

    python tools/r19/frame_times.py <exe> [<exe>...] [--modes 1,2,3] [--wait 6] [--save DIR]

Modes: 1 = every frame built (caches kept, an unchanged frame not drawn), 2 = and drawn
whole, 3 = and every layout and recording thrown away first (a build from scratch).
Prints, per exe and mode, the median over the log's seconds (the first second, the start,
left out): ms per build, its paint part, and builds a second.
"""

import glob
import os
import re
import statistics
import subprocess
import sys
import time

PHASES = re.compile(r"phases per build: build ([\d.]+) = input ([\d.]+) layout ([\d.]+) paint ([\d.]+) end ([\d.]+)")
BUILT = re.compile(r"\bbuilt (\d+) \(([\d.]+) ms")
DRAW = re.compile(r"draw ([\d.]+) ms per shown")


def all_logs():
    base = os.environ.get("LOCALAPPDATA", "")
    return {p: os.path.getsize(p) for p in glob.glob(os.path.join(base, "*", "logs", "*.log"))}


def one_run(exe, mode, wait):
    before = all_logs()
    env = dict(os.environ, DIL_FRAMES="1", DIL_FORCE_BUILD=str(mode))
    p = subprocess.Popen([exe, "--log"], env=env, cwd=os.path.dirname(exe))
    time.sleep(wait)
    p.kill()
    p.wait()
    text = ""
    for path, size in all_logs().items():
        start = before.get(path, 0)
        if size <= start:
            continue
        with open(path, "rb") as f:
            f.seek(start)
            chunk = f.read().decode("utf-8", "replace")
        if "dilframe" in chunk:
            text += chunk
    return [l for l in text.splitlines() if "dilframe" in l]


def summary(lines):
    builds = [tuple(float(x) for x in m.groups()) for m in map(PHASES.search, lines) if m][1:]
    rates = [int(m.group(1)) for m in map(BUILT.search, lines) if m][1:]
    draws = [float(m.group(1)) for m in map(DRAW.search, lines) if m][1:]
    if not builds:
        return None
    med = lambda i: statistics.median(b[i] for b in builds)
    return {
        "build": med(0), "input": med(1), "layout": med(2), "paint": med(3), "end": med(4),
        "per_s": statistics.median(rates) if rates else 0, "draw": statistics.median(draws) if draws else 0.0,
        "seconds": len(builds),
    }


def main(argv):
    modes, wait, save, exes = [1, 2, 3], 6.0, "", []
    i = 0
    while i < len(argv):
        if argv[i] == "--modes":
            modes = [int(x) for x in argv[i + 1].split(",")]; i += 2
        elif argv[i] == "--wait":
            wait = float(argv[i + 1]); i += 2
        elif argv[i] == "--save":
            save = argv[i + 1]; i += 2
        else:
            exes.append(os.path.abspath(argv[i])); i += 1
    print("exe\tmode\tms/build\tinput\tlayout\tpaint\tend\tdraw ms/shown\tbuilds/s\tseconds")
    for exe in exes:
        for mode in modes:
            lines = one_run(exe, mode, wait)
            if save:
                os.makedirs(save, exist_ok=True)
                side = "rdil" if os.sep + "rust" + os.sep in exe else "dil"
                name = f"{side}-{os.path.basename(os.path.dirname(exe))}-mode{mode}.txt"
                with open(os.path.join(save, name), "w", encoding="utf-8") as f:
                    f.write("\n".join(lines))
            s = summary(lines)
            if not s:
                print(f"{exe}\t{mode}\tno frame lines")
                continue
            print(f"{exe}\t{mode}\t{s['build']:.3f}\t{s['input']:.3f}\t{s['layout']:.3f}\t{s['paint']:.3f}\t{s['end']:.3f}\t{s['draw']:.3f}\t{s['per_s']:.0f}\t{s['seconds']}")


if __name__ == "__main__":
    main(sys.argv[1:])
