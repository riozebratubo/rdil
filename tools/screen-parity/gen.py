#!/usr/bin/env python3
"""The screen parity check's generator (run.ps1): for every screen in screens.txt, dilc's
C++ and rdilc's Rust of the same .dil, a driver for each that reads one script, and the
scripts.

    python gen.py <repo> <out dir> <dilc.exe> <rdilc.exe> [count=40] [seed=1]

A script is one op a line:

    set <property> <value>         a root property, through its generated setter
    press|move|release <x> <y>     a pointer event (surface px), routed by the next frame
    frame <w> <h> <scale>          one frame: build() into a draw list
                                   (hashed after it: every item's frame in tree order, the
                                   draw list's vertices, indices and commands)

Writes out/gen (dilc's files), out/rs (a cargo package: the Rust runner, one module a
screen), out/cpp_main.cpp, out/scripts/<screen>/sNNNN.txt and list.txt, and prints the
screens rdilc could not emit yet, with what was missing.
"""
import os
import random
import re
import subprocess
import sys

from screen_names import screen_name

# (a global written on one line ends there, not at a later component's closing brace)
GLOBAL = re.compile(r"^global (\w+)[^{]*\{([^\n}]*\}|.*?^\})", re.M | re.S)
GPROP = re.compile(r"^\s+property (int|real|bool|string|color)\s+(\w+)\s*:\s*(.+?)\s*$", re.M)


def global_resets(text, header, ns):
    """DIL's globals are the process's: what puts each settable property back to its
    initial value before a script, so one script's writes are not the next one's start.
    Only what is written as a plain literal; the rest keeps what it had."""
    out = []
    for name, body in GLOBAL.findall(text):
        for kind, prop, init in GPROP.findall(body):
            if ("set_%s(" % prop) not in header:
                continue   # a binding gives it: no setter
            if kind == "bool" and init in ("true", "false"):
                v = init
            elif kind in ("int", "real") and re.fullmatch(r"-?\d+(\.\d+)?", init):
                v = init
            elif kind == "string" and re.fullmatch(r'"[^"{\\]*"', init):
                v = "std::string(%s)" % init
            elif kind == "color" and re.fullmatch(r'"#[0-9a-fA-F]{6}"', init):
                h = init[2:-1]
                v = "dil::Color(0xFF%s%s%su)" % (h[4:6], h[2:4], h[0:2])
            else:
                continue
            out.append("%s::%s::set_%s(%s);" % (ns, name, prop, v))
        # a list of ints, and a struct of numbers written in the order it declares them
        for prop, items in re.findall(r"^\s+property list<int>\s+(\w+)\s*:\s*\[([-\d, ]*)\]\s*$", body, re.M):
            if ("set_%s(" % prop) in header:
                out.append("%s::%s::set_%s(std::vector<int>{%s});" % (ns, name, prop, items))
        for kind, prop, fields in re.findall(r"^\s+property ([A-Z]\w*)\s+(\w+)\s*:\s*\1\s*\{((?:\s*\w+\s*:\s*-?\d+\s*;?)+)\s*\}\s*$", body, re.M):
            if ("set_%s(" % prop) in header:
                out.append("%s::%s::set_%s(%s::%s{%s});" % (ns, name, prop, ns, kind, ", ".join(re.findall(r":\s*(-?\d+)", fields))))
    # DIL's controller is the process's too: none registered before a script
    for name in re.findall(r"^global (\w+)[^{\n]*\bcontroller\b", text, re.M):
        out.append("%s::%s::set_controller(nullptr);" % (ns, name))
    return out


PROP = re.compile(r"^    property (int|real|bool|string|color) (\w+)\s*(?::|$)", re.M)
COMP = re.compile(r"^(\w+)\s*:\s*\w+\s*\{", re.M)


def snake(name):
    out = []
    for i, c in enumerate(name):
        if c.isupper():
            prev = name[i - 1] if i else "_"
            nxt = name[i + 1] if i + 1 < len(name) else ""
            if i and prev != "_" and (prev.islower() or prev.isdigit() or (prev.isupper() and nxt.islower())):
                out.append("_")
            out.append(c.lower())
        else:
            out.append(c)
    s = "".join(out)
    # rdilc's snake(): a '_' more on a name the generated type has of its own, and nothing
    # starting set_ (the setters' prefix)
    if s.startswith("set_"):
        return "dil_p_" + s
    own = ("attach awake bind_sync construct detach dispatch element_at fast_frame flush flush_if flush_level from_name "
           "geo_moved grew hooks instance_at layout layout_dirty meas_depth models new new_root owner poll_scroll polled "
           "prop reflect reflect_mut run_changed set_prop sf_all sf_busy st step_anims sync sync_if tc update wake").split()
    bare = s.rstrip("_")
    if bare in own or bare.startswith(("dil_", "bp_set_", "seen_")) or re.match(r"(sf|h|tap|rep)\d", bare):
        return s + "_"
    return s


def values(kind, rnd):
    if kind == "int":
        return str(rnd.choice([0, 1, 2, 3, 7, 10, 42, -1, 100]))
    if kind == "real":
        return str(rnd.choice([0, 1, 0.5, 0.25, 10, 33.3, 120, 200, 260.5, -20]))
    if kind == "bool":
        return str(rnd.randint(0, 1))
    if kind == "color":
        return str((rnd.choice([255, 255, 128, 0]) << 24) | rnd.randrange(0, 1 << 24))
    return rnd.choice(["Hello", "", "a longer piece of text", "x"]).encode().hex() or "-"


def put(path, text):
    """Writes a generated file only when it says something else: the compilers that read
    it go by its date."""
    data = text if isinstance(text, bytes) else text.encode("utf-8")
    if os.path.exists(path) and open(path, "rb").read() == data:
        return
    with open(path, "wb") as f:
        f.write(data)


def settle(tmp, dst):
    """Moves what a compiler wrote into `tmp` to `dst`, leaving alone the files that
    came out the same."""
    for n in os.listdir(tmp):
        a = os.path.join(tmp, n)
        put(os.path.join(dst, n), open(a, "rb").read())
        os.remove(a)


def control_file(controls, style, stem):
    """The file of the controls library a module is made from: the style's own first,
    then the shared ones, then an opt-in module's (dilc's own order)."""
    chain = [style]
    for at in chain:        # the styles it stands on (controls/<style>/base.txt)
        base_file = os.path.join(controls, at, "base.txt")
        base = open(base_file).read().split()[:1] if os.path.exists(base_file) else []
        if base and base[0] not in chain and len(chain) < 8:
            chain.append(base[0])
    for d in chain + ["common", "nav", "audio", "inbound", "tray"]:
        p = os.path.join(controls, d, stem + ".dil")
        if os.path.exists(p):
            return p, d
    return None, None


MODULE_OF = {"nav": "nav", "audio": "audio", "inbound": "inbound", "tray": "tray"}


def main():
    # The controls mode (R8): `--style <s>` compiles every screen against the controls
    # library in that style -- dilc with DIL's (dil/controls, C++ bodies), rdilc with the
    # fork (controls, Rust bodies) -- and `--list <file>` names the screens.
    # `--modules a,b`: the opt-in element sets every screen of the list may use (the docs'
    # examples: tools/docs/doc_parity.ps1), for both compilers
    argv = sys.argv[1:]
    style, list_file, modules = None, "screens.txt", []
    for flag in ("--style", "--list", "--modules"):
        if flag in argv:
            at = argv.index(flag)
            if flag == "--style":
                style = argv[at + 1]
            elif flag == "--modules":
                modules = [m for m in argv[at + 1].split(",") if m]
            else:
                list_file = argv[at + 1]
            del argv[at:at + 2]
    repo, out, dilc, rdilc = argv[0:4]
    count = int(argv[4]) if len(argv) > 4 else 40
    seed = int(argv[5]) if len(argv) > 5 else 1
    here = os.path.dirname(os.path.abspath(__file__))
    gen = os.path.join(out, "gen")
    rs = os.path.join(out, "rs")
    tmp = os.path.join(out, "tmp")
    os.makedirs(gen, exist_ok=True)
    os.makedirs(os.path.join(rs, "src"), exist_ok=True)
    cxx_controls = os.path.join(repo, "dil", "controls")
    rdil = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    rs_controls = os.path.join(rdil, "controls")
    with_cxx = ["--controls", cxx_controls, "--style", style] if style else []
    with_rs = ["--controls", rs_controls, "--style", style] if style else []
    for m in modules:
        with_cxx += ["--module", m]
        with_rs += ["--module", m]
    if style:
        os.makedirs(tmp, exist_ok=True)
        for n in os.listdir(tmp):
            os.remove(os.path.join(tmp, n))
    screens = []
    missing = []
    rejected = 0
    controls = []   # (module, stem, folder) of each controls file a screen reaches
    for line in open(os.path.join(here, list_file)).read().split("\n"):
        rel = line.split("#")[0].strip()
        if not rel:
            continue
        # (a screen for some styles only: "material,fluent: <path>")
        if ": " in rel:
            only, rel = rel.split(": ", 1)
            if style not in only.split(","):
                continue
        path = os.path.join(rdil, rel[5:]) if rel.startswith("rdil/") else os.path.join(repo, rel)
        text = open(path, encoding="utf-8").read()
        comps = COMP.findall(text)
        if not comps:
            continue
        name = comps[-1]
        stem = screen_name(rel)
        mod = re.sub(r"\W", "_", stem)
        # A screen with native bodies of its own has a twin beside it, <stem>.cxx.dil:
        # dilc is given the twin (under the screen's own name) and rdilc reads the Rust.
        twin = path[:-4] + ".cxx.dil"
        cxx = path
        lexing = ["--native-cxx"]
        if os.path.exists(twin):
            os.makedirs(os.path.join(out, "twins"), exist_ok=True)
            cxx = os.path.join(out, "twins", stem + ".dil")
            with open(twin, encoding="utf-8") as a, open(cxx, "w", encoding="utf-8", newline="\n") as b:
                b.write(a.read())
            lexing = []
        elif stem != os.path.basename(rel)[:-4]:
            # another case of the same base name: dilc names its output after the file
            os.makedirs(os.path.join(out, "twins"), exist_ok=True)
            cxx = os.path.join(out, "twins", stem + ".dil")
            with open(path, "rb") as a, open(cxx, "wb") as b:
                b.write(a.read())
        own = []   # the opt-in modules this screen uses, as rdilc names them
        if style:
            # (the controls' bodies are Rust: a screen with bodies of its own has a twin)
            lexing = []
            while True:
                r = subprocess.run([rdilc, "--emit-rust", os.path.join(tmp, mod + ".rs"), path, *with_rs, *own], capture_output=True, text=True)
                more = re.findall(r'is an opt-in element: add "(\w+)"', r.stderr)
                more = [m for m in more if ["--module", m] not in [own[i:i + 2] for i in range(0, len(own), 2)]]
                if r.returncode == 0 or not more:
                    break
                for m in sorted(set(more)):
                    own += ["--module", m]
        else:
            r = subprocess.run([rdilc, "--emit-rust", os.path.join(rs, "src", mod + ".rs"), *lexing, path], capture_output=True, text=True)
        if r.returncode == 3:
            missing.append((rel, [l.split("rdilc: ")[-1] for l in r.stderr.strip().split("\n") if l]))
            continue
        if r.returncode != 0:
            if style:   # (every screen of this list is meant to compile)
                missing.append((rel, ["rdilc: " + r.stderr.strip()[:300]]))
                continue
            rejected += 1   # a case that is meant not to compile: the checker's own tests' business
            continue
        # a namespace of its own: many test screens are called Screen
        d = subprocess.run([dilc, cxx, "-o", tmp if style else gen, "--namespace", "ui_" + mod, *with_cxx, *own], capture_output=True, text=True)
        if d.returncode != 0:
            missing.append((rel, ["dilc: " + d.stderr.strip()[:200]]))
            continue
        if style:
            # The controls are compiled once, into dilc's own namespace, and every screen
            # sees them from its own.
            h = os.path.join(tmp, stem + ".dil.h")
            t = open(h, encoding="utf-8", errors="replace").read()
            t = t.replace("namespace ui_%s {" % mod, "namespace ui {}\nnamespace ui_%s {\nusing namespace ui;" % mod, 1)
            with open(h, "w", encoding="utf-8", newline="\n") as f:
                f.write(t)
            settle(tmp, gen)
            put(os.path.join(rs, "src", mod + ".rs"), open(os.path.join(gen, mod + ".rs"), "rb").read())
            os.remove(os.path.join(gen, mod + ".rs"))
            # ...and each controls file it reaches, with what those reach
            due_mods = re.findall(r"^use super::(\w+)::\*;", open(os.path.join(rs, "src", mod + ".rs"), encoding="utf-8").read(), re.M)
            bad = None
            while due_mods and not bad:
                cm = due_mods.pop()
                if any(x[0] == cm for x in controls):
                    continue
                cpath, folder = control_file(rs_controls, style, cm)
                if not cpath:
                    bad = "no controls file for module %s" % cm
                    break
                mods = ["--module", MODULE_OF[folder]] if folder in MODULE_OF else []
                r = subprocess.run([rdilc, "--emit-rust", os.path.join(tmp, cm + ".rs"), cpath, *with_rs, *mods], capture_output=True, text=True)
                if r.returncode != 0:
                    bad = "controls %s: rdilc: %s" % (cm, r.stderr.strip()[:300])
                    break
                d = subprocess.run([dilc, os.path.join(cxx_controls, folder, cm + ".dil"), "-o", tmp, *with_cxx, *mods], capture_output=True, text=True)
                if d.returncode != 0:
                    bad = "controls %s: dilc: %s" % (cm, d.stderr.strip()[:300])
                    break
                text_rs = open(os.path.join(tmp, cm + ".rs"), encoding="utf-8").read()
                put(os.path.join(rs, "src", cm + ".rs"), text_rs)
                os.remove(os.path.join(tmp, cm + ".rs"))
                settle(tmp, gen)
                controls.append((cm, cm, folder))
                due_mods += re.findall(r"^use super::(\w+)::\*;", text_rs, re.M)
            if bad:
                missing.append((rel, [bad]))
                continue
        # What it imports, each compiled on its own: into the screen's namespace for dilc,
        # and a sibling module for rdilc (D49). (An imported file that is also a screen of
        # its own would need two namespaces; there is none.)
        imports, due, failed = [], ([] if style else [(path, text)]), False
        while due and not failed:
            at_path, at_text = due.pop()
            for imp in re.findall(r'^\s*import\s+"([^"]+)\.dil"', at_text, re.M):
                p = os.path.join(os.path.dirname(at_path), imp + ".dil")
                istem = os.path.basename(imp)
                if any(x[1] == istem for x in imports):
                    continue
                imod = re.sub(r"\W", "_", istem)
                r = subprocess.run([rdilc, "--emit-rust", os.path.join(rs, "src", imod + ".rs"), "--native-cxx", p], capture_output=True, text=True)
                d = subprocess.run([dilc, p, "-o", gen, "--namespace", "ui_" + mod], capture_output=True, text=True)
                if r.returncode != 0 or d.returncode != 0:
                    missing.append((rel, ["import %s: %s" % (imp, (r.stderr + d.stderr).strip()[:200])]))
                    failed = True
                    break
                imports.append((imod, istem))
                due.append((p, open(p, encoding="utf-8").read()))
        if failed:
            continue
        # a component named as a Rust or runtime type is (rdilc's user_types.rs) <Name>_dilT
        gen_rs = os.path.join(rs, "src", mod + ".rs")
        if os.path.exists(gen_rs) and re.search(r"^pub struct %s_dilT\b" % re.escape(name), open(gen_rs, encoding="utf-8").read(), re.M):
            rs_name = name + "_dilT"
        else:
            rs_name = name
        # the root's own properties: the first component block that is the root's
        at = text.rfind("\n" + name) if not text.startswith(name) else 0
        props = [(k, n) for k, n in PROP.findall(text[at:])]
        # (one a binding gives has no setter: only what dilc made a setter for)
        header = open(os.path.join(gen, stem + ".dil.h"), encoding="utf-8", errors="replace").read()
        props = [(k, n) for k, n in props if ("set_%s(" % n) in header]
        resets = global_resets(text, header, "ui_" + mod)
        screens.append({"imports": imports, "rel": rel, "name": name, "rs_name": rs_name, "stem": stem, "mod": mod, "props": props, "resets": resets, "drops": "DropArea" in text, "plat": bool(re.search(r"Screen\.[a-z]|Application\.|Notification\.|\bonSuspended\b|\bonActivated\b", text)), "notify": "Notification." in text,"keys": any(w in text for w in ("Keys.", "KeyNavigation.", "Shortcut", "focus", "TextInput", "TextEdit")), "taps": any(w in text for w in ("onClicked", "Handler", "MouseArea", "Flickable", "ScrollView", "DropArea", "TouchArea"))})
        if style:   # (a control hears the pointer and the keys whatever the screen writes)
            screens[-1]["taps"] = screens[-1]["keys"] = True

    # ---- the Rust runner ----
    rust = os.path.abspath(os.path.join(here, "..", "..")).replace("\\", "/")
    put(os.path.join(rs, "Cargo.toml"),
        '[package]\nname = "screen_run%s"\nversion = "0.0.0"\nedition = "2024"\n\n[workspace]\n\n[dependencies]\n'
        'rdil-ui = { path = "%s/crates/rdil-ui" }\nrdil-render = { path = "%s/crates/rdil-render" }\nrdil-dyn = { path = "%s/crates/rdil-dyn" }\n\n'
        '[profile.release]\nopt-level = 2\n' % ("_" + style if style else "", rust, rust, rust))
    m = ["// Made by tools/screen-parity/gen.py: rdilc's side of the screen parity check.", "#![allow(clippy::all, unused_variables)]", "#![allow(warnings)]" if style else "", ""]
    for s in screens:
        m.append("mod %s;" % s["mod"])
    for imod in sorted({i[0] for s in screens for i in s["imports"]} - {s["mod"] for s in screens}):
        m.append("mod %s;" % imod)
    for cm, _, _ in sorted(controls):
        m.append("mod %s;" % cm)
    m.append(open(os.path.join(here, "runner_head.rs")).read())
    m.append("/// What the controls' files do as a program starts (D60).\nfn init_modules(cx: &mut Cx) {\n%s    let _ = cx;\n}\n" % "".join("    %s::dil_module_init(cx);\n" % cm for cm, _, _ in sorted(controls)))
    m.append("fn run_screen(name: &str, script: &str) -> Option<Hash> {\n    match name {")
    for s in screens:
        m.append('        "%s" => {' % s["stem"])
        # (each module's start-up code, once for the context, before anything is made: D60)
        m.append("            date::test_set_now(TEST_NOW);\n            let mut cx = Cx::manual();\n            init_modules(&mut cx);\n            %s::dil_module_init(&mut cx);\n            let mut s = %s::%s::new(&mut cx, None);\n            let root = s.root();" % (s["mod"], s["mod"], s["rs_name"]))
        m.append("            Some(drive(&mut cx, root, script, |s, cx, c, dl| s.build(cx, c, dl), |s, cx, c, dl| s.fast_frame(cx, c, dl), &mut s, |s, cx, c, name, v| match name {")
        for kind, p in s["props"]:
            conv = {"int": "num(v) as i32", "real": "num(v)", "bool": "num(v) != 0.0", "color": "Color::new(num(v) as u32)", "string": "text(v)"}[kind]
            m.append('                "%s" => s.set_%s(cx, c, %s),' % (p, snake(p), conv))
        m.append("                _ => {}\n            }))\n        }")
    m.append("        _ => None,\n    }\n}")
    put(os.path.join(rs, "src", "main.rs"), "\n".join(m) + "\n")

    # ---- the C++ runner ----
    c = ["// Made by tools/screen-parity/gen.py: dilc's side of the screen parity check."]
    for s in screens:
        c.append('#include "%s.dil.h"' % s["stem"])
    c.append(open(os.path.join(here, "runner_head.cpp")).read())
    c.append("static bool run_screen(const std::string& name, const std::string& script, Hash& R)\n{")
    for s in screens:
        c.append('    if (name == "%s")\n    {' % s["stem"])
        c.append("        reset_platform();")
        for r in s["resets"]:
            c.append("        " + r)
        c.append("        dil::settings::clear();   // after the resets, whose setters may write to it")
        c.append("        ui_%s::%s s;" % (s["mod"], s["name"]))
        c.append("        drive(s, script, R, [](ui_%s::%s& s, const std::string& name, const std::string& v) {\n            (void)s; (void)v;" % (s["mod"], s["name"]))
        for kind, p in s["props"]:
            conv = {"int": "(int)num(v)", "real": "num(v)", "bool": "num(v) != 0.0", "color": "dil::Color((uint32_t)num(v))", "string": "text(v)"}[kind]
            c.append('            if (name == "%s") s.set_%s(%s);' % (p, p, conv))
        c.append("        });\n        return true;\n    }")
    c.append("    return false;\n}\n")
    c.append(open(os.path.join(here, "runner_tail.cpp")).read())
    put(os.path.join(out, "cpp_main.cpp"), "\n".join(c) + "\n")
    with open(os.path.join(out, "cpp_sources.txt"), "w", newline="\n") as f:
        stems = [s["stem"] for s in screens]
        stems += sorted({i[1] for s in screens for i in s["imports"]} - set(stems))
        stems += sorted(x[1] for x in controls)
        f.write("\n".join(os.path.join(gen, x + ".dil.cpp").replace("\\", "/") for x in stems) + "\n")

    # ---- the scripts ----
    names = []
    for s in screens:
        d = os.path.join(out, "scripts", s["stem"])
        os.makedirs(d, exist_ok=True)
        for i in range(count):
            rnd = random.Random(seed * 7919 + i * 31 + sum(map(ord, s["stem"])))
            L = []
            box = lambda: "%s %s %s" % (rnd.choice([320, 400, 411.5, 800]), rnd.choice([480, 600, 731.25]), rnd.choice([1, 1, 2, 2.625, 1.5]))
            b = box()
            # (the mouse and the keys held are the process's: as the last script left them)
            L.append("leave")
            L.append("mods 0")
            L.append("frame " + b)
            for _ in range(rnd.randint(3, 14)):
                k = rnd.random()
                if k < 0.6 and s["props"]:
                    for _ in range(rnd.randint(1, 3)):
                        kind, p = rnd.choice(s["props"])
                        L.append("set %s %s" % (p, values(kind, rnd)))
                elif k < 0.7:
                    b = box()
                elif s["keys"] and k < 0.85:
                    # a few keys, pressed and let go; some typed, some repeated, some with keys held
                    for _ in range(rnd.randint(1, 4)):
                        code, text = rnd.choice([(0x20, "-"), (0x01000012, "-"), (0x01000013, "-"), (0x01000014, "-"), (0x01000015, "-"), (0x01000004, "-"), (0x01000000, "-"),
                                                 (0x01000001, "-"), (0x01000002, "-"), (0x35, "5"), (0x41, "a"), (0x4B, "k"), (0x01000072, "-"), (0x53, "s"), (0x01000030, "-")])
                        mods = rnd.choice([0, 0, 0, 0, 0x04000000, 0x02000000, 0x06000000, 0x08000000])
                        L.append("key 1 %d %d %s 0" % (code, mods, text))
                        if rnd.random() < 0.3:
                            L.append("frame " + b)
                        if rnd.random() < 0.15:
                            L.append("key 1 %d %d %s 1" % (code, mods, text))
                        L.append("key 0 %d %d - 0" % (code, mods))
                        L.append("frame " + b)
                elif s["taps"]:
                    # a tap somewhere, sometimes a drag away or a long hold
                    w, h = float(b.split()[0]), float(b.split()[1])
                    # (small things sit near the top left: half the taps go there)
                    reach = rnd.choice([1.0, 1.0, 0.4, 0.15])
                    x, y = round(rnd.uniform(0, w * reach), 1), round(rnd.uniform(0, min(h, 420.0) * reach), 1)
                    j = rnd.random()
                    if s["drops"] and rnd.random() < 0.5:
                        # what sits near the top left carried towards the middle, and let go
                        sc = float(b.split()[2])
                        x, y = 40.0 * sc, 40.0 * sc
                        L.append("press %s %s" % (x, y))
                        L.append("frame " + b)
                        if rnd.random() < 0.3:
                            L.append("mods %d" % rnd.choice([0x04000000, 0x02000000, 0x08000000]))
                        for _ in range(rnd.randint(2, 7)):
                            x, y = x + rnd.choice([30, 45, 10]) * sc, y + rnd.choice([30, 40, 5, -10]) * sc
                            L.append("move %s %s" % (x, y))
                            L.append("frame " + b)
                        L.append("release %s %s" % (x, y))
                        L.append("frame " + b)
                        L.append("mods 0")
                        continue
                    if j < 0.2:
                        # the wheel turned there, sometimes with a key held
                        if rnd.random() < 0.2:
                            L.append("mods %d" % rnd.choice([0x04000000, 0x02000000, 0]))
                        for _ in range(rnd.randint(1, 3)):
                            L.append("wheel %s %s %s %s" % (x, y, rnd.choice([0, 0, 1]), rnd.choice([1, -1, 2, -0.5])))
                            L.append("frame " + b)
                        continue
                    if j < 0.35:
                        # a mouse over it, moving, and sometimes gone
                        for _ in range(rnd.randint(1, 3)):
                            L.append("hover %s %s" % (x, y))
                            L.append("frame " + b)
                            x, y = x + rnd.choice([3, -20, 60]), y + rnd.choice([2, 15, -30])
                        if rnd.random() < 0.4:
                            L.append("leave")
                        continue
                    if j < 0.5:
                        # two fingers, pinched and turned
                        x2, y2 = x + rnd.choice([30, 60, -40]), y + rnd.choice([0, 25, -20])
                        L.append("press %s %s" % (x, y))
                        L.append("frame " + b)
                        L.append("press2 %s %s" % (x2, y2))
                        L.append("frame " + b)
                        for _ in range(rnd.randint(1, 4)):
                            x, y = x + rnd.choice([-8, 5, 0]), y + rnd.choice([-6, 4, 12])
                            x2, y2 = x2 + rnd.choice([10, -4, 25]), y2 + rnd.choice([8, -12, 0])
                            L.append("move %s %s" % (x, y))
                            L.append("move2 %s %s" % (x2, y2))
                            L.append("frame " + b)
                        if rnd.random() < 0.5:
                            L.append("release %s %s" % (x, y))
                            L.append("frame " + b)
                            L.append("release2 %s %s" % (x2, y2))
                        else:
                            L.append("release2 %s %s" % (x2, y2))
                            L.append("release %s %s" % (x, y))
                        L.append("frame " + b)
                        continue
                    L.append("press %s %s" % (x, y))
                    L.append("frame " + b)
                    if rnd.random() < 0.35:
                        for _ in range(rnd.choice([1, 1, 3, 6])):
                            x, y = x + rnd.choice([2, 40, -15, 9]), y + rnd.choice([1, -60, 20, 0])
                            L.append("move %s %s" % (x, y))
                            L.append("frame " + b)
                    elif rnd.random() < 0.15:
                        for _ in range(rnd.choice([30, 60])):   # held
                            L.append("frame " + b)
                    L.append("release %s %s" % (x, y))
                for _ in range(rnd.choice([1, 1, 1, 2, 4])):
                    L.append("frame " + b)
            # Fast frames: after some of the frames, a few the host would draw without
            # building -- refused wherever nothing fast is running, which is checked too.
            # (a generator of its own: the scripts are otherwise what they were)
            fr = random.Random(seed * 104729 + i * 17 + sum(map(ord, s["stem"])))
            F = []
            for line in L:
                F.append(line)
                if line.startswith("frame ") and fr.random() < 0.3:
                    F.extend(["fast"] * fr.choice([1, 1, 2, 3, 8]))
            L = F
            # What a host tells the app, to the screens that read it or hear of it
            # (a generator of its own too)
            if s["plat"]:
                pr = random.Random(seed * 15485863 + i * 13 + sum(map(ord, s["stem"])))
                P = []
                for line in L:
                    P.append(line)
                    if line.startswith("frame ") and pr.random() < 0.4:
                        for _ in range(pr.choice([1, 1, 2, 3])):   # several between two frames
                            facts = ["plat dark %d" % pr.randint(0, 1),
                                     "plat size %d %d" % (pr.choice([360, 800]), pr.choice([640, 400])),
                                     "plat keyboard %d" % pr.choice([0, 280]),
                                     "plat app %d" % pr.randint(0, 3),
                                     "plat app %d" % pr.randint(0, 3)]
                            if s["notify"]:   # (only theirs: other screens' scripts stay as they were)
                                facts += ["plat tap %d" % pr.randint(0, 9)] * 5
                            P.append(pr.choice(facts))
                        P.append(line)
                L = P
            path = os.path.join(d, "s%04d.txt" % i)
            with open(path, "w", newline="\n") as f:
                f.write("\n".join(L) + "\n")
            names.append("%s %s" % (s["stem"], path))
    with open(os.path.join(out, "list.txt"), "w", newline="\n") as f:
        f.write("\n".join(names) + "\n")
    print("%d screens, %d scripts (%d not emitted yet, %d the checker rejects)" % (len(screens), len(names), len(missing), rejected))
    for rel, why in missing:
        print("not yet: %s: %s" % (rel, "; ".join(why)))


if __name__ == "__main__":
    main()
