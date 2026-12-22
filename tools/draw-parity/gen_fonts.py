#!/usr/bin/env python3
"""Font scripts for the parity check (run.ps1 -Fonts): random but seeded. Each script
loads a few faces (the repo's and some of Windows'), registers families, then measures,
lays out, draws and hit-tests text through font_ops.inc / font_ops.rs' ops, and dumps the
atlas textures at the end. Font state carries over from script to script in both runners
alike (DIL's is process-wide), so families are named per script and `f_fresh` puts the
settings back.

    python gen_fonts.py <out dir> [count] [seed] [hyphen]

`hyphen`: styles ask for hyphenation in some language (run.ps1 -Fonts -Hyphen).
`bidi`: more right-to-left text, directional marks, and styles with a direction
(run.ps1 -Fonts -Bidi).
"""
import os
import random
import subprocess
import sys

WORDS = list(("the quick brown fox jumps over a lazy dog AV To WAVE Type fi fl office "
         "Tokyo, 2026. e-mail user@example.com https://example.org/a/very/long/path?with=query "
         "supercalifragilisticexpialidocious (parenthesised) 3.14159 100% $5 don't \"quoted\" "
         "na\u00efve caf\u00e9 \u00dcber stra\u00dfe \u0391\u03b8\u03ae\u03bd\u03b1 \u03b5\u03bb\u03bb\u03b7\u03bd\u03b9\u03ba\u03ac "
         "\u041c\u043e\u0441\u043a\u0432\u0430 \u043f\u0440\u0438\u0432\u0435\u0442 \u65e5\u672c\u8a9e\u306e\u30c6\u30ad\u30b9\u30c8 \u4e2d\u6587 \ud55c\uad6d\uc5b4 "
         "\uf015 \uf007 \uf00c \u2192 \u2026 \u00a9 \u2014 \u2013 \u00bd \U0001F600 \u05e9\u05dc\u05d5\u05dd \u0645\u0631\u062d\u0628\u0627").split(" "))
ODD = ["\t", "\n", "\r\n", "\u2028", "\u00ad", "\u00a0", "  ", "\u3000", "\x0b", "\x0c", "\u0085", "\u200b", "-", "/"]


def repo_fonts():
    here = os.path.dirname(os.path.abspath(__file__))
    # the fonts of DIL's checkout: DIL_ROOT, else the one beside rdil
    repo = os.path.abspath(os.environ.get("DIL_ROOT") or os.path.join(here, "..", "..", "..", "dil"))
    out = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", "*.ttf", "*.otf", "*.ttc"], cwd=repo, capture_output=True, text=True).stdout
    files = [os.path.join(repo, p) for p in out.splitlines() if p]
    win = os.path.join(os.environ.get("WINDIR", "C:\\Windows"), "Fonts")
    for n in ["segoeui.ttf", "segoeuib.ttf", "arial.ttf", "arialbd.ttf", "ariali.ttf", "times.ttf", "calibri.ttf",
              "consola.ttf", "georgia.ttf", "tahoma.ttf", "verdana.ttf", "msgothic.ttc", "malgun.ttf", "seguisym.ttf"]:
        files.append(os.path.join(win, n))
    if len(sys.argv) > 4 and sys.argv[4] in ("shaping", "emoji"):
        if sys.argv[4] == "emoji":
            files.extend([os.path.join(win, "seguiemj.ttf")] * 1)
        for n in ["nirmala.ttf", "Nirmala.ttc", "leelawui.ttf", "LeelawUI.ttf", "david.ttf"]:
            files.append(os.path.join(win, n))
    return sorted(set(f for f in files if os.path.isfile(f)))


def hx(b):
    if isinstance(b, str):
        b = b.encode("utf-8", "surrogatepass")
    return b.hex() if b else "-"


def main():
    out = sys.argv[1]
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 200
    seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
    hyphen = len(sys.argv) > 4 and sys.argv[4] == "hyphen"
    emoji = len(sys.argv) > 4 and sys.argv[4] == "emoji"
    shaping = emoji or (len(sys.argv) > 4 and sys.argv[4] == "shaping")
    if emoji:
        # pictures: faces, a skin tone, a family (joined), a flag, a keycap, symbols
        WORDS.extend("\U0001F600 \U0001F44D\U0001F3FD \U0001F468\u200d\U0001F469\u200d\U0001F467 \U0001F1EF\U0001F1F5 1\ufe0f\u20e3 \u2764\ufe0f \u2600 \u2705 \U0001F680 \U0001F308 \U0001F3A8 \U0001F9E1 \u263a\ufe0f \U0001F4A9 \u00a9\ufe0f \U0001FAE0".split(" ") * 4)
    bidi = shaping or (len(sys.argv) > 4 and sys.argv[4] == "bidi")
    if shaping:
        # joined, stacked and reordered scripts, marks, ligatures, flags, jamo
        WORDS.extend("\u0627\u0644\u0644\u063a\u0629 \u0644\u0627 \u0915\u094d\u0937\u093f \u0939\u093f\u0928\u094d\u0926\u0940 \u0e2a\u0e27\u0e31\u0e2a\u0e14\u0e35 \u0e19\u0e49\u0e33 e\u0301\u0323 office affluent \u1112\u1161\u11ab \U0001F1E7\U0001F1F7 \u05e9\u05b8\u05c1\u05dc\u05d5\u05b9\u05dd \u0628\u0650\u0633\u0652\u0645\u0650 a\u200db \u0995\u09cd\u09b7 \u0ba4\u0bae\u0bbf\u0bb4\u0bcd".split(" ") * 3)
    if bidi:
        WORDS.extend("\u05e9\u05dc\u05d5\u05dd \u05e2\u05d5\u05dc\u05dd \u05d0\u05d1\u05d2 (\u05d3\u05d4\u05d5) \u0645\u0631\u062d\u0628\u0627 \u0628\u0627\u0644\u0639\u0627\u0644\u0645 \u0661\u0662\u0663 123 [\u05d0] \u200f \u200e \u202b \u202c \u2067 \u2069 \u202e \u05d0\u05d1, \u0627\u0644\u0639\u0631\u0628\u064a\u0629! a\u0301 \u05e9\u05c1".split(" ") * 3)
    os.makedirs(out, exist_ok=True)
    rnd = random.Random(seed)
    fonts = repo_fonts()
    if not fonts:
        sys.exit("no fonts found")

    def px():
        r = rnd.random()
        if r < 0.02:
            return rnd.choice(["0", "-4", "0.4", "300", "1e9", "nan"])
        if r < 0.5:
            return str(rnd.choice([10, 11, 12, 13, 14, 16, 18, 20, 24, 28, 32, 48]))
        return "%.3f" % rnd.uniform(6, 72)

    def width():
        r = rnd.random()
        if r < 0.15:
            return "0"
        if r < 0.2:
            return rnd.choice(["1", "-10", "1e9", "nan", "0.5"])
        return "%.2f" % rnd.uniform(20, 420)

    def pt():
        return "%.2f %.2f" % (rnd.uniform(-20, 420), rnd.uniform(-20, 300))

    def col():
        return str(rnd.choice([0xFF000000, 0xFFFFFFFF, 0x80112233, 0x00FFFFFF, rnd.getrandbits(32)]))

    def text():
        r = rnd.random()
        if r < 0.03:
            return b""
        parts = []
        for _ in range(rnd.randint(1, 40 if rnd.random() < 0.8 else 220)):
            parts.append(rnd.choice(WORDS))
            parts.append(rnd.choice(ODD) if rnd.random() < 0.12 else " ")
        b = "".join(parts).encode("utf-8")
        if rnd.random() < 0.08:
            # some of it broken: a cut sequence, a stray continuation, an overlong lead
            at = rnd.randint(0, len(b))
            b = b[:at] + rnd.choice([b"\xff", b"\x80", b"\xe2\x82", b"\xf0\x9f", b"\xc0\xaf", b"\xed\xa0\x80", b"\xf7\xbf\xbf\xbf"]) + b[at:]
        if rnd.random() < 0.1:
            b += rnd.choice([b"\n", b"  ", b"\n\n", b"\t"])
        return b

    def cps():
        s = " ".join(rnd.choice(WORDS) for _ in range(rnd.randint(1, 8)))
        if rnd.random() < 0.3:
            s += rnd.choice(ODD)
        return [ord(c) for c in s]

    for si in range(count):
        lines = []
        add = lines.append
        add("begin 0 0 640 480")
        add("f_fresh")
        cjk = [f for f in fonts if os.path.basename(f).lower() in ("msgothic.ttc", "malgun.ttf")]
        if si % 40 == 39 and cjk:
            # the atlas filled: big ideographs frame after frame, until pages are wiped to
            # make room (and, in one frame alone, until there is none)
            add("f_load %s" % hx(rnd.choice(cjk)))
            add("f_load %s" % hx(rnd.choice(fonts)))
            if rnd.random() < 0.5:
                add("f_sdf")
            add("f_frame")
            for fr in range(rnd.randint(10, 16)):
                per = 1200 if fr == 7 and rnd.random() < 0.5 else rnd.randint(60, 140)
                c = [rnd.randint(0x4E00, 0x9FA0) if rnd.random() < 0.9 else rnd.randint(0x41, 0x7A) for _ in range(per)]
                add("f_cps %d %s" % (len(c), " ".join(map(str, c))))
                size = rnd.choice([48, 56, 64, 64.5, 96])
                if rnd.random() < 0.7:
                    add("f_draw_cps %d %s 4 %d %s 0 %d" % (rnd.randint(1, 2), size, 10 + fr * 20, col(), len(c)))
                else:
                    add("f_style 1 %s %d %d 0 %d 0 1 0 0 0 0 0" % (size, rnd.choice([0, 1, 2]), rnd.randint(0, 1), rnd.randint(0, 1)))
                    add("f_draw_styled 4 %d %s 0 %d" % (10 + fr * 20, col(), len(c)))
                add(rnd.choice(["f_stats", "f_flush", "f_pin 16 16 3", "f_stats"]))
                add("f_frame")
            add("f_stats")
            add("f_flush")
            add("tex_all")
            with open(os.path.join(out, "s%04d.txt" % si), "w", newline="\n") as f:
                f.write("\n".join(lines) + "\n")
            continue
        nf = rnd.randint(1, 4)
        for _ in range(nf):
            add("f_load %s" % hx(rnd.choice(fonts)))
        if emoji and rnd.random() < 0.7:
            add("f_load %s" % hx(os.path.join(os.environ.get("WINDIR", "C:\\Windows"), "Fonts", "seguiemj.ttf")))
            nf += 1
        if rnd.random() < 0.15:
            f = rnd.choice(fonts)
            size = os.path.getsize(f)
            add("f_load_mem %s %d" % (hx(f), rnd.choice([0, 3, 11, 100, 4096, size // 2, size - 1, size - 100])))
            nf += 1
        if rnd.random() < 0.1:
            add("f_named %s %s" % (hx("n%d" % rnd.randint(0, 6)), hx(rnd.choice(fonts))))
            nf += 1
        if rnd.random() < 0.05:
            add("f_load %s" % hx("no/such/font.ttf"))
            nf += 1

        def face(allow_none=0.05):
            return 0 if rnd.random() < allow_none else rnd.randint(1, nf)

        fams = ["s%dx%d" % (si, k) for k in range(3)]

        def fam():
            r = rnd.random()
            if r < 0.1:
                return "-"
            if r < 0.2:
                return hx("nowhere%d" % si)
            return hx(rnd.choice(fams))

        for _ in range(rnd.randint(0, 6)):
            add("f_reg %s %d %d %d" % (hx(rnd.choice(fams)), rnd.choice([100, 300, 400, 400, 500, 600, 700, 900, 0, -5]), rnd.randint(0, 1), face()))
        add("f_default %d %s" % (face(), rnd.choice(["16", "14", "0", "20.5"])))
        if rnd.random() < 0.5:
            add("f_default_family %s" % fam())
        if rnd.random() < 0.2:
            add("f_style_family %s" % fam())
        if rnd.random() < 0.2:
            add("f_app %s %s" % (fam(), rnd.choice(["0", "12", "15.5"])))
        if rnd.random() < 0.2:
            add("f_frame_scale %s" % rnd.choice(["1", "1.5", "2", "2.625", "0"]))
        if rnd.random() < 0.2:
            add("f_default_scale %s" % rnd.choice(["1", "2", "0"]))
        if rnd.random() < 0.25:
            add("f_em 1")
        if rnd.random() < 0.1:
            add("f_kerning 0")
        if rnd.random() < 0.3:
            k = rnd.randint(0, 3)
            add("f_pool %d %s %d" % (k, " ".join(str(face()) for _ in range(k)), rnd.randint(0, 3)))
        if rnd.random() < 0.25:
            add("f_sdf")
        if rnd.random() < 0.35:
            # the system's rasteriser (DirectWrite on Windows), and which faces it smooths
            add("f_raster %d" % rnd.choice([1, 1, 2]))
            if rnd.random() < 0.5:
                add("f_smoothing %d" % rnd.randint(0, 2))
        add("f_frame")

        def style():
            add("f_style %d %s %d %d %s %d %d %d %s %s %d %s %d" % (
                face(), px(), rnd.choice([0, 0, 0, 1, 2]), int(rnd.random() < 0.15),
                rnd.choice(["0", "0", "0", "20", "31.5"]), int(rnd.random() < 0.15), int(rnd.random() < 0.1),
                int(rnd.random() < 0.9), rnd.choice(["0", "0", "0", "1.5", "-0.5"]), rnd.choice(["0", "0", "0", "3"]),
                int(rnd.random() < 0.12), rnd.choice(["0", "0", "0", "2"]), int(rnd.random() < 0.1)))
            if bidi and rnd.random() < 0.4:
                add("f_dir %d" % rnd.choice([0, 1, 2, 2]))
            if shaping and rnd.random() < 0.3:
                add("f_hyph 0 %s -" % hx(rnd.choice(["ar", "sr", "tr", "en", "hi", "ur"])))
            if hyphen and rnd.random() < 0.7:
                langs = ["en", "en", "de", "en-GB", "de-CH", "pt_BR", "fr", "ru", "el", "xx", "EN-us", ""]
                add("f_hyph %d %s %s" % (int(rnd.random() < 0.85), hx(rnd.choice(langs)), hx(rnd.choice(langs + [""] * 12))))

        def spans(n):
            k = rnd.random()
            out = []
            if k < 0.3 or n == 0:
                pass
            elif k < 0.6:
                # in order, none over another: rich text's (more than eight takes the halving walk)
                cuts = sorted(rnd.randint(0, n) for _ in range(rnd.choice([2, 4, 12, 30])))
                for a, b in zip(cuts, cuts[1:]):
                    if rnd.random() < 0.8:
                        out.append((a, b))
            else:
                for _ in range(rnd.randint(1, 12)):
                    a = rnd.randint(0, n)
                    out.append((a, rnd.randint(a, n) if rnd.random() < 0.9 else rnd.randint(0, n)))
            s = "f_spans %d" % len(out)
            for a, b in out:
                s += " %d %d %d %s %s %d %d %d %d %d" % (a, b, face(0.5), rnd.choice(["0", "0", px()]), col(), rnd.randint(0, 1),
                                                    int(rnd.random() < 0.3), rnd.choice([0, 1, 2]), rnd.randint(0, 1), rnd.choice([0, 0, 1, 2, 3]))
            add(s)

        style()
        t = text()
        add("f_text %s" % hx(t))
        spans(len(t))
        laid = False
        pushed = 0
        for _ in range(rnd.randint(8, 40)):
            k = rnd.random()
            if k < 0.08:
                style()
            elif k < 0.16:
                t = text()
                add("f_text %s" % hx(t))
                spans(len(t))
                laid = False
            elif k < 0.34:
                add("f_layout %s %d %d %d %d" % (width(), rnd.randint(0, 3), rnd.choice([0, 0, 0, 1, 2, 3]), rnd.choice([0, 0, 0, 1, 2, 3, 4, 5]), int(rnd.random() < 0.25)))
                laid = True
            elif k < 0.48 and laid:
                add("f_draw %s %s %d %s" % (pt(), col(), rnd.randint(0, 4), rnd.choice(["0", width()])))
            elif k < 0.54 and laid:
                n = rnd.randint(1, 12)
                add("f_hit %s %d %s %d %s" % (pt(), rnd.randint(0, 4), rnd.choice(["0", width()]), n, " ".join(pt() for _ in range(n))))
            elif k < 0.58 and laid:
                add("f_lines %s %d %s" % ("%.2f" % rnd.uniform(-5, 50), rnd.randint(0, 4), rnd.choice(["0", width()])))
            elif k < 0.63:
                add("f_measure %d %s %s" % (face(), px(), width()))
            elif k < 0.67:
                add("f_draw_text %d %s %s %s %s" % (face(), px(), pt(), col(), width()))
            elif k < 0.73:
                c = cps()
                add("f_cps %d %s" % (len(c), " ".join(map(str, c))))
                a = rnd.randint(0, len(c))
                b = rnd.randint(a, len(c))
                j = rnd.random()
                if j < 0.35:
                    add("f_draw_cps %d %s %s %s %d %d" % (face(), px(), pt(), col(), a, b + rnd.choice([0, 0, 3])))
                elif j < 0.7:
                    add("f_draw_styled %s %s %d %d" % (pt(), col(), a, b))
                else:
                    sa = rnd.randint(a, b)
                    add("f_edit %d %d %s %d %d %s %s %s" % (a, b, "%.1f" % rnd.uniform(-5, 200), sa, rnd.randint(sa, b), pt(), col(), col()))
            elif k < 0.77:
                add("f_select %s %d %d" % (fam(), rnd.choice([100, 400, 500, 550, 600, 700, 900, 0]), rnd.randint(0, 1)))
            elif k < 0.81:
                add("f_metrics %d %s" % (face(), px()))
            elif k < 0.83:
                add("f_names %d" % face())
            elif k < 0.87:
                c = cps() + [0x4E2D, 0xF015, 0x1F600, 0xAD, 9, 0x7F, 0xFFFD, 0x10FFFF, 0xD800]
                n = rnd.randint(1, 12)
                add("f_adv %d %s %d %s" % (face(), px(), n, " ".join(str(rnd.choice(c)) for _ in range(n))))
                add("f_kern %d %s %d %s" % (face(), px(), n, " ".join("%d %d" % (rnd.choice(c), rnd.choice(c)) for _ in range(n))))
            elif k < 0.89:
                add("f_gid %d %s %d %d %d %s %s" % (face(), px(), rnd.choice([0, 1, 36, 40, 68, 100, 300, 900, -1]), rnd.choice([0, 0, 1, 2]), rnd.randint(0, 1), pt(), col()))
            elif k < 0.91:
                add("f_deco %d %s %d %d %s %s %s %s" % (face(), px(), rnd.randint(0, 2), rnd.randint(0, 3), "%.2f" % rnd.uniform(0, 100), "%.2f" % rnd.uniform(0, 300), "%.2f" % rnd.uniform(0, 200), col()))
            elif k < 0.93:
                if rnd.random() < 0.6:
                    add("f_pin %d %d %d" % (rnd.choice([1, 8, 64, 256, 0, 2000]), rnd.choice([1, 4, 16, 0]), rnd.randint(0, 255)))
                else:
                    add("f_pin_at %d" % rnd.randint(-1, 6))
            elif k < 0.95:
                add(rnd.choice(["f_frame", "f_frame", "f_flush", "f_stats", "f_stats"]))
            elif k < 0.96:
                add(rnd.choice(["f_reset", "f_lost", "f_raster %d" % rnd.randint(0, 2), "f_smoothing %d" % rnd.randint(0, 2)]))
                add("f_frame")
            elif k < 0.98 and pushed < 3:
                j = rnd.random()
                if j < 0.5:
                    add("push_xf 1 0 0 1 %s" % pt())
                elif j < 0.8:
                    add("push_xf %s 0 0 %s %s" % (rnd.choice(["2", "1.5", "0.5"]), rnd.choice(["2", "1.5", "0.5"]), pt()))
                else:
                    add("push_xf 0.9 0.2 -0.2 0.9 %s" % pt())
                pushed += 1
            elif k < 0.99:
                add("dump")
            else:
                # text as a path (dil_path_text.cpp), then the path's points and a fill of it
                add("p_clear")
                if rnd.random() < 0.3:
                    add("p_tol %s" % rnd.choice(["0.25", "0.05", "1"]))
                words = " ".join(rnd.choice(WORDS) for _ in range(rnd.randint(1, 4)))
                add("p_text %s %s %d %d %s %s %d" % (fam(), px(), rnd.choice([400, 700, 0]), rnd.randint(0, 1), hx(words), pt(), rnd.randint(0, 1)))
                add("p_dump")
        for _ in range(pushed):
            add("pop_xf")
        add("f_stats")
        add("f_flush")
        if rnd.random() < 0.5:
            add("tex_all")
        with open(os.path.join(out, "s%04d.txt" % si), "w", newline="\n") as f:
            f.write("\n".join(lines) + "\n")
    with open(os.path.join(out, "list.txt"), "w", newline="\n") as f:
        for si in range(count):
            f.write(os.path.abspath(os.path.join(out, "s%04d.txt" % si)) + "\n")
    print("%d scripts in %s" % (count, out))


if __name__ == "__main__":
    main()
