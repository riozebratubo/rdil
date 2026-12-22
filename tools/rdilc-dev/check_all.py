"""Whether what rdilc writes compiles, for every screen of DIL's that both compilers take: an
emitter that says nothing is not yet one that is right. Runs tools/screen-parity/gen.py over a
list of them and `cargo check` over the Rust it wrote; compares nothing (run.ps1 does).

    python check_all.py <repo> [--style simple] [--lists <n>]

With --lists nothing is compiled: the screens are written as lists of at most n for run.ps1
(tools/screen-parity/out/all-<style>-<k>.txt), which runs both sides and compares.

Without --style the screens that use no control; with it, those that do. A screen with native
C++ bodies or native types is left out: its Rust would need the app's own.
"""
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

argv = sys.argv[1:]
repo = os.path.abspath(argv[0])
style = argv[argv.index("--style") + 1] if "--style" in argv else None
parity = os.path.join(repo, "rust", "tools", "screen-parity")
dilc = os.path.join(repo, "build", "dilc", "bin", "dilc.exe")
rdilc = os.path.join(repo, "rust", "target", "release", "rdilc.exe")
work = os.path.join(parity, "out", "all-" + (style or "plain"))
import shutil
shutil.rmtree(work, ignore_errors=True)
os.makedirs(work, exist_ok=True)

files = subprocess.run(["git", "-C", repo, "ls-files", "-z", "*.dil"], capture_output=True).stdout.decode("utf-8").split("\0")
files = [f for f in files if f and re.fullmatch(r"[\w./-]+", f, re.A) and not f.startswith(("rust/", "dil/controls/", "zed/", "dil/preview/"))]


def run(*a):
    return subprocess.run(a, capture_output=True, text=True, errors="replace", cwd=repo)


def own_code(f, seen=()):
    """Whether the file, or one it imports, needs code or a name of the app's own."""
    try:
        src = re.sub(r"//.*", "", open(os.path.join(repo, f), encoding="utf-8", errors="replace").read())
    except OSError:
        return True
    if re.search(r"\bnative\b|\bTestCase\b|\bRequest\b|\bQuery\b|\bDocumentPage\b|\bVideo\b|\bWebSocket\b|\bProcess\b" + ("" if style else r"|\bToolTip\b"), src):
        return True
    here = os.path.dirname(f)
    return any(i not in seen and own_code(os.path.normpath(os.path.join(here, i)), (*seen, f, i)) for i in re.findall(r'import\s+"([^"]+\.dil)"', src))


def takes(f):
    # (a module of the runner's is main already)
    if os.path.basename(f) == "main.dil" or own_code(f):
        return None
    out = os.path.join(work, "try", re.sub(r"\W", "_", f))
    os.makedirs(out, exist_ok=True)
    plain = run(rdilc, "--emit-rust", out + ".rs", "--native-cxx", f).returncode == 0
    # (the parser's stress tests: a chain of 4000 ifs is 32 MB of Rust, and rustc takes 10 GB)
    if plain and os.path.getsize(out + ".rs") > 1_000_000:
        return None
    if style is None:
        return f if plain and run(dilc, f, "-o", out).returncode == 0 else None
    if plain:
        return None
    with_rs = ["--controls", os.path.join(repo, "rust", "controls"), "--style", style]
    with_cxx = ["--controls", os.path.join(repo, "dil", "controls"), "--style", style]
    ok = run(rdilc, "--emit-rust", out + ".rs", f, *with_rs).returncode == 0 and run(dilc, f, "-o", out, *with_cxx).returncode == 0
    return f if ok else None


def names(f):
    """The modules the runner gets for a screen: its own and what it imports."""
    out, todo = set(), [f]
    while todo:
        x = todo.pop()
        stem = re.sub(r"\W", "_", os.path.basename(x)[:-4].lower())
        if stem in out:
            continue
        out.add(stem)
        try:
            src = open(os.path.join(repo, x), encoding="utf-8", errors="replace").read()
        except OSError:
            continue
        todo += [os.path.normpath(os.path.join(os.path.dirname(x), i)) for i in re.findall(r'import\s+"([^"]+\.dil)"', re.sub(r"//.*", "", src))]
    return out


with ThreadPoolExecutor(max_workers=8) as pool:
    ok = [f for f in pool.map(takes, files) if f]
print(len(ok), "screens", flush=True)

# each batch one crate, no module name in it twice
batches = []
for f in ok:
    mine = names(f)
    for b in batches:
        if not b[0] & mine:
            b[0].update(mine)
            b[1].append(f)
            break
    else:
        batches.append((set(mine), [f]))

if "--lists" in argv:
    most, k = int(argv[argv.index("--lists") + 1]), 0
    for _, batch in batches:
        for i in range(0, len(batch), most):
            open(os.path.join(parity, "out", "all-%s-%d.txt" % (style or "plain", k)), "w", newline="\n").write("".join(f + "\n" for f in batch[i : i + most]))
            k += 1
    print(k, "lists")
    sys.exit(0)

env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(repo, "rust", "target", "screen-parity"), RUSTFLAGS="-Awarnings", CARGO_TERM_COLOR="never")
total, screens = 0, 0
for n, (_, batch) in enumerate(batches):
    listed = os.path.join(parity, "out", "all-%s.txt" % (style or "plain"))
    open(listed, "w", newline="\n").write("".join(f + "\n" for f in batch))
    out = os.path.join(work, str(n))
    os.makedirs(out, exist_ok=True)
    extra = ["--style", style] if style else []
    g = run(sys.executable, os.path.join(parity, "gen.py"), repo, out, dilc, rdilc, "1", "1", "--list", os.path.relpath(listed, parity), *extra)
    print("batch", n, "\n".join((g.stdout + g.stderr).strip().splitlines()[-4:]), flush=True)
    c = subprocess.run(["cargo", "check", "--message-format", "short"], cwd=os.path.join(out, "rs"), env=env, capture_output=True, text=True, errors="replace")
    errors = [l for l in c.stderr.splitlines() if re.search(r": error|^error", l) and "could not compile" not in l]
    by = {}
    for l in errors:
        m = re.match(r"src[\\/]([\w/\\]+)\.rs", l)
        by.setdefault(m.group(1) if m else "", []).append(l)
    for k, v in sorted(by.items()):
        print("==", k or "(the crate)", len(v))
        for l in v[:3]:
            print("   ", l[:230])
    total, screens = total + len(errors), screens + len(by)
print(total, "errors in", screens, "screens")
