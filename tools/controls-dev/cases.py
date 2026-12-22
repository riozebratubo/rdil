"""DIL's tests/controls-core/cases.ps1 through rdilc and controls: v10's controls and
theming rules. Each case's first line says what must happen:

    // expect: ok             rdilc emits it without a warning
    // expect: warning: <t>   rdilc emits it and warns with <t> in what it says
    // expect: <text>         rdilc refuses it, <text> in what it says

and its second line, optionally, the styles: `// style: material` (the default), `simple`
or `both`. (cases.ps1 then syntax-checks the C++ of an ok case with the NDK's clang; here
the emitted Rust of the ok cases is compiled by `--compile`, into tests/controls' crate.)

    python tools/controls-dev/cases.py [--filter text] [--rdilc path] [--compile]

Run from . Needs target/release/rdilc.exe (cargo build -p rdilc --release).
"""
import glob
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.normpath(os.path.join(HERE, "..", ".."))
CASES = os.path.normpath(os.path.join(RUST, "..", "tests", "controls-core", "cases"))
OUT = os.path.join(RUST, "target", "controls-cases")


def expectation(path):
    lines = open(path, encoding="utf-8").read().split("\n")
    first = lines[0].strip() if lines else ""
    second = lines[1].strip() if len(lines) > 1 else ""
    want = first[len("// expect:"):].strip() if first.startswith("// expect:") else None
    styles = ["material"]
    if second.startswith("// style:"):
        s = second[len("// style:"):].strip()
        styles = ["material", "simple"] if s == "both" else [s]
    return want, styles


def run(rdilc, path, style):
    name = os.path.splitext(os.path.basename(path))[0]
    os.makedirs(os.path.join(OUT, style), exist_ok=True)
    out = os.path.join(OUT, style, name + ".rs")
    p = subprocess.run([rdilc, "--emit-rust", out, path, "--controls", "controls", "--style", style], cwd=RUST, capture_output=True, text=True, errors="replace")
    return p.returncode, (p.stdout + p.stderr).replace("\r", ""), out


def main():
    args = sys.argv[1:]
    flt = args[args.index("--filter") + 1] if "--filter" in args else ""
    rdilc = args[args.index("--rdilc") + 1] if "--rdilc" in args else os.path.join(RUST, "target", "release", "rdilc.exe")
    n = bad = 0
    emitted_ok = []
    for path in sorted(glob.glob(os.path.join(CASES, "*.dil"))):
        name = os.path.basename(path)
        if flt and flt not in name:
            continue
        want, styles = expectation(path)
        if want is None:
            print("%-44s no `// expect:` line" % name)
            bad += 1
            continue
        for style in styles:
            n += 1
            code, said, out = run(rdilc, path, style)
            tag = "%s [%s]" % (name, style)
            if "not emitted yet" in said:
                why = "; ".join(l.split("rdilc: ", 1)[-1] for l in said.split("\n") if "not emitted yet" in l)
                print("%-44s NOT EMITTED: %s" % (tag, why[:300]))
                bad += 1
            elif want == "ok":
                if code != 0 or "warning" in said:
                    print("%-44s want ok, got %d: %s" % (tag, code, said.strip()[:300]))
                    bad += 1
                else:
                    emitted_ok.append((name, style, out))
            elif want.startswith("warning:"):
                text = want[len("warning:"):].strip()
                if code != 0 or "warning" not in said or text not in said:
                    print("%-44s want a warning '%s', got %d: %s" % (tag, text, code, said.strip()[:300]))
                    bad += 1
                else:
                    emitted_ok.append((name, style, out))
            else:
                if code == 0 or want not in said:
                    print("%-44s want a refusal '%s', got %d: %s" % (tag, want, code, said.strip()[:300]))
                    bad += 1
    print("%d runs, %d as expected, %d not" % (n, n - bad, bad))
    with open(os.path.join(OUT, "emitted.txt"), "w", encoding="utf-8", newline="\n") as f:
        for name, style, out in emitted_ok:
            f.write("%s\t%s\t%s\n" % (name, style, out))
    return 0 if bad == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
