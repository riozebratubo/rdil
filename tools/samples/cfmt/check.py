"""Runs cfmt_probe (calc.rs's c_fmt_g / c_fmt_e) over many values and compares each with
Python's %-formatting, which is C's printf. Prints the mismatches.

    python tools/samples/cfmt/check.py
"""
import os, random, subprocess, struct, sys
here = os.path.dirname(os.path.abspath(__file__))
exe = os.path.join(here, "cfmt_probe.exe")
subprocess.run(["rustc", "-O", "-o", exe, os.path.join(here, "cfmt_probe.rs")], check=True)
random.seed(7)
vals = [0.0, -0.0, 1.0, -1.0, 0.1, 0.2, 0.30000000000000004, 1e12, 999999999999.5, 1e-5, 1e-9, 123456.789, 1.5e15, 2.5, 0.5, 1e21, 1e-310, 5e-324, 1.7976931348623157e308, 9007199254740993.0, 100000.0, 1000000.0, 0.0001, 0.00001]
for _ in range(4000):
    e = random.randint(-30, 30)
    vals.append(random.uniform(-1, 1) * 10 ** e)
    vals.append(struct.unpack("d", struct.pack("Q", random.getrandbits(63)))[0])
vals = [v for v in vals if v == v and abs(v) != float("inf")]
inp = os.path.join(here, "values.txt")
open(inp, "w").write("\n".join(repr(v) for v in vals))
out = subprocess.run([exe, inp], capture_output=True, text=True, check=True).stdout.splitlines()
bad = 0
for v, line in zip(vals, out):
    want = "|".join(["%.12g" % v, "%.17g" % v, "%.10e" % v, "%.6g" % v])
    if line != want:
        bad += 1
        if bad <= 10:
            print("value", repr(v), "\n  rust", line, "\n  c   ", want)
print(f"{len(vals)} values, {bad} differ")
sys.exit(1 if bad else 0)
