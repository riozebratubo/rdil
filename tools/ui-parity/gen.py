#!/usr/bin/env python3
"""Scripts for the layout parity check (run.ps1): trees of items built by hand, as a
generated screen builds them, then rounds of writes, marks and layout passes.

    python gen.py <out dir> [count] [seed]

One op a line; ui_run.cpp and crates/rdil-ui/examples/ui_run.rs read the same script and
print one line of hashes each.

    new item|rect|vlayout|hlayout|gridlayout|row|column|flow|grid|stack|text|richtext|mdtext   -> the next index
    t <i> text <utf-8 as hex> | family <name or -> | <field> <number>     a Text's own fields
    link <i> <x> <y>                       linkAt, in dp from the text's corner
    new image|borderimage|animatedimage    (i <i> playing|paused|frame <n> on the last)
    atick <root> <seconds>                 one tick at that time on the frame clock, then a short wait
    wait                                   the short wait alone (25 ms: a worker finishes what it was asked)
    i <i> source <path as hex or -> | <field> <number>     an Image's own fields
    tick <root> | settle <root>            one tick; ticks until no picture is loading
    budget <bytes> | cache                 the picture cache's budget; its bytes and count hashed
    tap <item> <policy 0..3> <accept 0|1> <long press ms, -1 unwritten>     a TapHandler on the item
    hset <handler> enabled|margin <number>
    press|pmove|prelease <id> <x> <y> <seconds>   a pointer event, pushed
    pcancel <seconds>
    hoverh <item> | wheelh <item> <vertical> <accepts> <modifiers>
    dragh <item> <x axis> <y axis> <threshold px, -1 usual> <target item, -1 none> <x min> <x max>
    mpress|mmove|mrelease <id> <x> <y> <seconds>  the same from a mouse
    hover <x> <y> <seconds> | leave <seconds> | mods <bits> | wheel <x> <y> <dx> <dy> <seconds>
    new mousearea                          an Item that is a MouseArea
    aset <item> <field> <number>           a MouseArea's own: hover buttons prevent keep propagate hold target axis minx
                                           maxx threshold smoothed filter cursor, and refuse (the handlers that say no)
    focus <item> <0|1> | force <item> | fset <item> scope|tab|within <0|1>
    keys <item> <after item> <flip bits> | keyfor <item> <key> | kset <item> enabled|forward <n>
    keynav <item> <0..5 left right up down tab backtab, 6 before_keys> <item or 0|1>
    shortcut <parent> <sequence, _ for a space> <application> <auto repeat> | sset <n> <0|1>
    key <down> <code> <modifiers> <text or -> <repeat>
    new flickable|scrollv|scrollh | flset <item> <field> <number> | pullmode <0|1>
    ftick <root> <w> <h> <scale> <dt> <seconds>   one tick, then every Flickable's state hashed
    awheel <item> <dx> <dy> <seconds>             a wheel over the middle of an item
    new droparea                             a DropArea (an Item)
    an new seq|par|pause <ms>|action|number|color|rotation | add <group> <kid> | prop <i> <slot> <aimed> <channels>
       | set <i> loops|always|backward|say|ms|easing|from|to|dir <v> | slot <s> 4 values 4 aims
       | start|stop|restart|pause|resume|complete <i> | tick <dt> <settled>
    tr new <floats> <animation or -1> | bind <animation> <tree> <0|1|2> | set <i> v.. | to <i> <ms> <curve> <delay>
       <iterations> <direction> <holder> v.. | step <dt>      a Behavior's property
    anim new <floats> | set <i> v.. | to <i> <ms> <curve> <delay> <iterations> <direction> v.. | frame <time> | step <dt>
    ease <type> <amplitude> <period> <overshoot> <steps> <n> <n points>   a curve walked end to end
    bi <name> <args>                    a builtin (dil_builtins.h): strings as hex of their UTF-8 ("-" for
                                        the empty one), numbers as written; what it gives back is hashed
    new toucharea                            a MultiPointTouchArea (an Item)
    tset <touch area> mouse|max <number>
    dattach <item> <hot x> <hot y> <drag type> <supported> <proposed> <keys a,b or ->
    daim <item> <area or -1> <dx> <dy>       its hot spot put that far from the area's corner
    dactive <item> <0|1> | ddrop <item> | dcancel <item>
    dropset <area> keys <a,b or -> | say <bits>
    ext enter|move|over <area or -1> <dx> <dy> | drop <area> <dx> <dy> <files> <text or -> | leave | actions <supported> <modifiers>
    bar <view> <vertical> <indicator> <policy 0 as needed 1 off 2 on> <box it is written in, -1 attached>
    bset <bar> policy|interactive|min|padding|linger|fade|hover|active|track <number>
    route <root> <w> <h> <scale> <seconds> the pushed events through the tree: what fired, hashed
    p <i> <property> <number>              the container's own: spacing padding left_padding ... rtl clip
                                           columns rows row_spacing column_spacing uniform ttb
                                           h_item_align v_item_align page_len current
    c <i> <field> <number>                 the panel: color border_color (packed ABGR) radius border
                                           border_aligned radius_tl.. border_l..
    grad <i> <angle> <n> (<at> <colour>)*  the gradient; n 0 takes it away
    origin <i> <0..8>                      transformOrigin
    xf <i> clear | rot ox oy angle z | scale ox oy sx sy | move dx dy
    static <i>                             a subtree the compiler proved static
    repaint_all | invalidate | paint_caching <0|1> | dynamic <0|1> | paint_check <0|1>
    render <root> <w> <h> <scale>          the draw list, the cache counters and the check's mismatches
    la <i> <field> <number>                Layout.*: fill_w fill_h pref_w pref_h stretch_h stretch_v margins
                                           left_margin ... row column v_align along center
    add <parent> <child>
    move <item> <to> <at>
    size <i> w|h <mode 0 fill,1 content,2 affine> <frac> <off>
    f <i> <field> <number>                 x y z min_w max_w min_h max_h implicit_w implicit_h stretch
                                           align column_span row_span opacity rotation scale
    b <i> <field> <0|1>                    visible no_layout mirror_children clip popup_content
    mirror <i> <-1|0|1>
    anchor <i> <edge 0..6> <target: index, -1 none, -2 the parent marker> <line 0..7>
    am <i> <which 0..8> <number>           margins, the four edge margins, the three offsets, alignWhenCentered
    motion <i> <live> <k> <x> <y> <w> <h>
    relayout <i> | rearrange <i> | repaint <i> | relayout_all
    incremental <0|1>
    layout <root> <w> <h> <scale>          measure, resolve the mirroring, arrange_to
    arrange <root> <w> <h> <scale>         the same through arrange() itself (a whole pass)
    check <root> <w> <h> <scale>           a whole pass after the incremental one: mismatches counted
    implicit <i>
    dump
"""
import os
import random
import sys


def main():
    out = sys.argv[1]
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 300
    seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
    # "items": only Item and Rectangle, as the first slice was checked
    only_items = len(sys.argv) > 4 and sys.argv[4] == "items"
    # "layout": nothing painted, as the layout slice was checked
    no_paint = len(sys.argv) > 4 and sys.argv[4] in ("items", "layout")
    LAYOUTS = ["vlayout", "hlayout", "gridlayout", "row", "column", "flow", "grid", "stack"]
    TEXTS = ("text", "richtext", "mdtext")
    no_text = len(sys.argv) > 4 and sys.argv[4] in ("items", "layout", "paint")
    PLAIN = ["Hello", "Hello, world", "The quick brown fox jumps over the lazy dog", "", "A", "two\nlines here",
             "Stra\u00dfe \u00e9l\u00e8ve \u041f\u0440\u0438\u0432\u0435\u0442", "a-very-long-unbroken-word-that-does-not-fit-anywhere",
             "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore.",
             "  spaces   between   words  ", "1 + 2 = 3; e = mc\u00b2", "it's the user's 2nd try"]
    RICH = ["plain in a rich text", "<b>bold</b> and <i>italic</i> and <u>under</u>", "a <a href=\"one\">link</a> and <a href=\"two\">another</a> one",
            "<font color=\"#ff0000\" size=\"+2\">big red</font> then small", "x<br>y &amp; z &lt;tag&gt;", "<s>struck</s> <b><i>both</i></b> text that goes on for a while to wrap"]
    MD = ["# Heading\n\nA paragraph with **bold**, *italic* and `code`.", "- one\n- two\n- three", "a [link](http://x.y) here", "plain markdown text"]
    hexs = lambda s: s.encode("utf-8").hex() or "00"
    IMAGES = ("image", "borderimage", "animatedimage")
    # "anim": scripts with animations in them (they wait 25 ms a tick, so only when asked)
    with_anim = len(sys.argv) > 4 and sys.argv[4] == "anim"
    no_image = len(sys.argv) > 4 and sys.argv[4] in ("items", "layout", "paint", "text")
    no_input = len(sys.argv) > 4 and sys.argv[4] in ("items", "layout", "paint", "text", "image", "anim")
    # pictures of DIL's checkout (DIL_ROOT, else the one beside rdil), small ones, by absolute path: found while running
    import subprocess
    repo = os.path.abspath(os.environ.get("DIL_ROOT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "dil"))
    listed = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", "samples/*.png", "samples/*.jpg", "samples/*.gif", "tests/data/*.png", "tests/data/*.jpg", "tests/data/*.gif", "docs/images/*.jpg"], cwd=repo, capture_output=True, text=True).stdout.split("\n")
    PICTURES = sorted(os.path.join(repo, f).replace("\\", "/") for f in listed if f and os.path.getsize(os.path.join(repo, f)) < 40000)[::7][:14]
    GIFS = [os.path.join(repo, f).replace("\\", "/") for f in ("samples/demo/images/spin.gif", "samples/imageformats/images/spinner.gif")]
    SOURCES = PICTURES + ["image://probe/40x30x1", "image://probe/64x64x2", "image://probe/9x200x3", "image://probe/0x0x1", "image://sized/5",
                          "image://sized/0", "image://nobody/x", "C:/no/such/picture.png", "assets/none.png", "file:///" + PICTURES[0] if PICTURES else "x"]
    FREE = ("item", "rect")
    # Tab, Backtab, the arrows, Escape, Back, Return, and a few letters
    KEYS = [0x01000001, 0x01000002, 0x01000012, 0x01000014, 0x01000013, 0x01000015, 0x01000000, 0x01000061, 0x01000004, 0x41, 0x4B, 0x43, 0x61]
    SEQS = ["Ctrl+K", "Ctrl+K,_Ctrl+C", "A", "Escape", "Ctrl+K,_Ctrl+K", "Shift+Tab", "Ctrl+A", "nothing"]
    os.makedirs(out, exist_ok=True)
    names = []
    for s in range(count):
        rnd = random.Random(seed * 100003 + s)
        L = []
        add = L.append
        num = lambda: rnd.choice([0, 0, 1, 4, 8, 10, 12.5, 16, 24, 33.3, 40, 64, 100, 150.25, 200, 320, -5, -20])
        pos = lambda: rnd.choice([0, 0, 0, 3, 7.5, 10, 20, 42, 100, -8])
        n = rnd.randint(2, 14)
        parent = {0: None}
        kids = {0: []}
        kind = {}
        ntaps = [0]   # the handlers made so far
        areas = []
        aims = []     # the items something listens on
        views = []
        dropz = []    # the DropAreas, in the order they were made
        ntouch = [0]
        draggers = []
        nbars = [0]
        barred = []   # the bars' places among the items
        stops = []
        keyed = []
        nshort = [0]
        pinches = []

        def new(i, plain):
            kind[i] = rnd.choice(["item", "rect", "rect"]) if only_items or rnd.random() < plain else rnd.choice(LAYOUTS)
            if i > 0 and not no_text and rnd.random() < 0.3:
                kind[i] = rnd.choice(["text", "text", "text", "richtext", "mdtext"])
            if not no_image and rnd.random() < 0.22:
                kind[i] = rnd.choice(["image", "image", "image", "borderimage"])
            if with_anim and i > 0 and rnd.random() < 0.3:
                kind[i] = "animatedimage"
            # a view: content bigger than what shows it
            if not no_input and rnd.random() < 0.16:
                kind[i] = rnd.choice(["flickable", "flickable", "scrollv", "scrollh"])
                views.append(i)
            # an Item may be a MouseArea: laid out and painted as one, and it hears the pointer
            if kind[i] == "item" and not no_input and rnd.random() < 0.15:
                add("new toucharea")
                if rnd.random() < 0.6:
                    add("tset %d mouse 1" % ntouch[0])
                if rnd.random() < 0.4:
                    add("tset %d max %d" % (ntouch[0], rnd.choice([1, 2, 0])))
                ntouch[0] += 1
                aims.append(i)
            elif kind[i] == "item" and not no_input and rnd.random() < 0.2:
                dropz.append(i)
                add("new droparea")
            elif kind[i] == "item" and not no_input and rnd.random() < 0.45:
                areas.append(i)
                add("new mousearea")
                ntaps[0] += 1
                aims.append(i)
            else:
                add("new " + kind[i])

        if rnd.random() < 0.5:
            # the builtin library: strings, numbers, colours
            hx = lambda s: s.encode("utf-8").hex() or "-"
            WORDS = ["", "a", "abc", "Hello, World", "  padded \t", "Stra\u00dfe", "\u00e9l\u00e8ve \u041f\u0440\u0438\u0432\u0435\u0442", "a,b,,c", "x.y.z",
                     "\u65e5\u672c\u8a9e", "e\u0301\U0001F600!", "%1 and %2 and %L1 %10", "$& $$ $` $'", "aaa", "\u2003wide spaces\u3000", "\u03a3\u039f\u03a3"]
            NUMS = ["", "0", "12", "-7", "+3.5", "1e3", "1e", "0x1F", "0b101", "0o17", " 42 ", "3,14", "abc", "1.5.2", "Infinity", "-Infinity", ".5", "5.",
                    "2147483648", "-2147483649", "99999999999", "1e400", "12px", "\u00a0 8 \u2003"]
            REALS = [0, 1, -1, 0.5, 2.5, 0.125, 1.005, -1.005, 1234.567, 123456789.0, 0.00001234, 1e21, 1e-7, 0.3, 2.675, 100, 999999.5, 0.1, 3.14159265, 1e300, -0.0]
            b_word = lambda: hx(rnd.choice(WORDS))
            b_num = lambda: hx(rnd.choice(NUMS))
            b_small = lambda: rnd.choice([-3, -1, 0, 1, 2, 3, 5, 8, 40, 0x7FFFFFFF])
            b_unit = lambda: rnd.choice([0, 1, 0.5, 0.25, 0.75, 0.1, 1.5, -0.2, 0.333])
            b_col = lambda: (rnd.choice([255, 255, 128, 0, 64]) << 24) | rnd.randrange(0, 1 << 24)
            for _ in range(rnd.randint(4, 30)):
                b_f = rnd.choice(["length", "chars", "upper", "lower", "trim", "trimStart", "trimEnd", "slice", "substring", "charAt", "at", "cpat", "fromcp",
                                "starts", "ends", "includes", "indexOf", "lastIndexOf", "split", "replace", "replaceAll", "padStart", "padEnd", "repeat",
                                "toFloat", "isFloat", "toNumber", "toInt", "isInt", "parseInt", "parseFloat", "number", "itos", "eqic", "cmpic",
                                "urlenc", "urldec", "b64enc", "b64dec", "arg", "argnum", "g6", "fixed",
                                "rgba", "hsla", "hsva", "darker", "lighter", "tint", "alpha", "channel"])
                if b_f in ("length", "chars", "upper", "lower", "trim", "trimStart", "trimEnd", "urlenc", "b64enc"):
                    add("bi %s %s" % (b_f, b_word()))
                elif b_f in ("slice", "substring"):
                    add("bi %s %s %d %d" % (b_f, b_word(), b_small(), b_small()))
                elif b_f in ("charAt", "at", "cpat"):
                    add("bi %s %s %d" % (b_f, b_word(), b_small()))
                elif b_f == "fromcp":
                    add("bi fromcp %d %d %d" % (rnd.choice([65, 0xE9, 0x1F600, -1, 0xD800, 0x110000]), rnd.choice([66, 0x3A3, 0]), rnd.choice([67, 0x65E5])))
                elif b_f in ("starts", "ends", "includes", "eqic", "cmpic", "arg"):
                    add("bi %s %s %s" % (b_f, b_word(), rnd.choice([b_word(), hx("a"), hx(","), hx("STRASSE"), hx("\u03c3\u03bf\u03c2")])))
                elif b_f in ("indexOf", "lastIndexOf"):
                    add("bi %s %s %s %d" % (b_f, b_word(), rnd.choice([hx("a"), hx(","), hx("\u00e9"), hx("."), "-"]), b_small()))
                elif b_f == "split":
                    add("bi split %s %s %d" % (b_word(), rnd.choice([hx(","), hx("."), hx(" "), "-", hx("aa")]), rnd.choice([-1, -1, 0, 1, 2, 5])))
                elif b_f in ("replace", "replaceAll"):
                    add("bi %s %s %s %s" % (b_f, b_word(), rnd.choice([hx("a"), hx(","), hx("."), "-", hx("l")]), rnd.choice([hx("-"), hx("[$&]"), hx("$$"), hx("$`|$'"), "-"])))
                elif b_f in ("padStart", "padEnd"):
                    add("bi %s %s %d %s" % (b_f, b_word(), rnd.choice([0, 3, 8, 12, -1]), rnd.choice([hx(" "), hx("0"), hx("ab"), hx("\u00e9"), "-"])))
                elif b_f == "repeat":
                    add("bi repeat %s %d" % (b_word(), rnd.choice([0, 1, 3, -2])))
                elif b_f in ("toFloat", "isFloat", "toNumber"):
                    add("bi %s %s %d" % (b_f, b_num(), rnd.choice([46, 44])))
                elif b_f in ("toInt", "isInt", "parseFloat", "number"):
                    add("bi %s %s" % (b_f, b_num()))
                elif b_f == "parseInt":
                    add("bi parseInt %s %d" % (b_num(), rnd.choice([0, 10, 16, 2, 36, 1, 37])))
                elif b_f == "itos":
                    add("bi itos %d %d" % (rnd.choice([0, 255, -255, 2147483647, -2147483648, 35]), rnd.choice([10, 16, 2, 36, 1])))
                elif b_f == "urldec":
                    add("bi urldec %s" % rnd.choice([hx("a%20b"), hx("%C3%A9l%C3%A8ve"), hx("100%"), hx("%zz%4"), hx("%E6%97%A5"), b_word()]))
                elif b_f == "b64dec":
                    add("bi b64dec %s" % rnd.choice([hx("aGVsbG8="), hx("aGVsbG8"), hx("w6lsw6h2ZQ=="), hx("a"), hx("ab=c"), hx("a GVs\nbG8="), hx("!!!!"), "-"]))
                elif b_f == "argnum":
                    add("bi argnum %s %s" % (hx(rnd.choice(["%1", "v=%1!", "%L1", "none"])), rnd.choice(REALS)))
                elif b_f == "g6":
                    add("bi g6 %s" % rnd.choice(REALS + [0.5 * 10 ** rnd.randint(-8, 8) + 1, 1.5, 2.5e-5, 123456.5, 1234565.0, 0.1234565]))
                elif b_f == "fixed":
                    add("bi fixed %s %d" % (rnd.choice(REALS), rnd.choice([0, 1, 2, 3, 6, 20, 100, -1])))
                elif b_f in ("rgba", "hsla", "hsva"):
                    add("bi %s %s %s %s %s" % (b_f, rnd.choice([b_unit(), 2.25, -1.5]) if b_f != "rgba" else b_unit(), b_unit(), b_unit(), b_unit()))
                elif b_f in ("darker", "lighter"):
                    add("bi %s %d %s" % (b_f, b_col(), rnd.choice([1, 1.2, 1.6, 2, 0.5, 0, 3, 1.05])))
                elif b_f == "tint":
                    add("bi tint %d %d" % (b_col(), b_col()))
                elif b_f == "alpha":
                    add("bi alpha %d %s" % (b_col(), b_unit()))
                else:
                    add("bi channel %d %d" % (b_col(), rnd.randrange(0, 4)))
        if rnd.random() < 0.5:
            # a few easing curves, each walked end to end
            for _ in range(rnd.randint(1, 4)):
                ty = rnd.randrange(0, 51)
                pts = []
                if ty == 49:
                    pts = rnd.choice([[0.42, 0, 0.58, 1], [0.1, 0.9, 0.2, 1], [0.7, -0.4, 0.4, 1.4], [0, 0, 1, 1], [0.3, 0.3]])
                elif ty == 50:
                    pts = rnd.choice([[0.2, 0.1, 0.4, 0.9, 0.5, 0.5, 0.6, 0.6, 0.9, 1.2, 1, 1], [0.25, 0.1, 0.25, 1, 1, 1], [0.1, 0.5, 0.3, 0.2, 0.4, 0.4, 0.5, 0.9, 0.8, 0.8, 0.7, 0.7], [0.5]])
                add("ease %d %s %s %s %d %d %s" % (ty, rnd.choice([1, 1, 2, 0.5, -1, 0]), rnd.choice([0.3, 0.3, 0.7, -1, 0.05]), rnd.choice([1.70158, 3, -1, 0]),
                                                 rnd.choice([10, 37, 64, 200]), len(pts), " ".join(str(v) for v in pts)))
        if rnd.random() < 0.4:
            # values on their way: told where to go, stepped on the frame clock, told again
            at = [rnd.choice([0.0, 5.0, 100.0])]
            widths = [rnd.choice([1, 1, 2, 4]) for _ in range(rnd.randint(1, 4))]
            add("anim frame %.3f" % at[0])
            for w in widths:
                add("anim new %d" % w)
            vals = lambda w: " ".join(str(rnd.choice([0, 1, 10, 100, -40, 255, 0.5, 37.25])) for _ in range(w))
            for _ in range(rnd.randint(4, 30)):
                k = rnd.random()
                i = rnd.randrange(0, len(widths))
                if k < 0.12:
                    add("anim set %d %s" % (i, vals(widths[i])))
                elif k < 0.45:
                    add("anim to %d %s %d %s %d %d %s" % (i, rnd.choice([0, 100, 250, 250, 16, 1000, -1, 33.3]), rnd.randrange(0, 49), rnd.choice([0, 0, 0, 50, 120, 5]),
                                                       rnd.choice([1, 1, 1, 2, 3, 0, -1]), rnd.choice([0, 0, 1, 2, 3]), vals(widths[i])))
                else:
                    dt = rnd.choice([0.016, 0.016, 0.016, 0.008, 0.033, 0.1, 0.5, 0.0])
                    for _ in range(rnd.randint(1, 6)):
                        at[0] += dt
                        add("anim frame %.3f" % at[0])
                        add("anim step %s" % dt)
        if rnd.random() < 0.45:
            # animation elements: a few trees, started, ticked, stopped and started again
            kinds = []
            def an_new(k):
                add("an new %s%s" % (k, " %s" % rnd.choice([0, 30, 100, 250]) if k == "pause" else ""))
                kinds.append(k)
                i = len(kinds) - 1
                if rnd.random() < 0.3:
                    add("an set %d loops %d" % (i, rnd.choice([2, 3, 0, -1, -2, 1])))
                if rnd.random() < 0.15:
                    add("an set %d always 1" % i)
                if k in ("spring", "smoothed"):
                    for _ in range(rnd.choice([1, 1, 1, 2])):
                        s = rnd.randrange(0, 8)
                        w = [1, 1, 1, 2, 4, 4, 1, 2][s]
                        add("an prop %d %d %d %d" % (i, s, rnd.randint(0, 1), rnd.choice([0, w]) if w == 1 else w))
                    if rnd.random() < 0.4:
                        add("an set %d from %s" % (i, rnd.choice([0, 10, -90, 350, 100])))
                    if rnd.random() < 0.7:
                        add("an set %d to %s" % (i, rnd.choice([100, 0, 720, -30, 180, 10])))
                    if k == "spring":
                        for field, values, odds in (("spring", [2, 3, 0.5, 5, 30, 0], 0.85), ("damping", [0.2, 0.1, 0.5, 1, 0.02, 2], 0.8), ("mass", [1, 2, 0.5, 0], 0.3),
                                                    ("epsilon", [0.01, 0.25, 1], 0.4), ("modulus", [360, 100], 0.15), ("velocity", [200, 50, 1000, 0], 0.35)):
                            if rnd.random() < odds:
                                add("an set %d %s %s" % (i, field, rnd.choice(values)))
                    else:
                        for field, values, odds in (("velocity", [200, 50, 1000, 0, -1], 0.6), ("duration", [300, 100, 0, 1000], 0.5), ("maxeasing", [0, 50, 200, 1000], 0.5),
                                                    ("reversing", [0, 1, 2], 0.5)):
                            if rnd.random() < odds:
                                add("an set %d %s %s" % (i, field, rnd.choice(values)))
                if k in ("number", "color", "rotation"):
                    for _ in range(rnd.choice([1, 1, 1, 2, 0])):
                        # (a slot is as many floats as its number says: the animation moves that many)
                        s = rnd.randrange(0, 8)
                        w, own = [1, 1, 1, 2, 4, 4, 1, 2][s], 4 if k == "color" else 1
                        add("an prop %d %d %d %d" % (i, s, rnd.randint(0, 1), rnd.choice([0, w]) if w == own else w))
                    if rnd.random() < 0.8:
                        add("an set %d ms %s" % (i, rnd.choice([100, 250, 16, 40, 0, 1000, 33.3])))
                    if rnd.random() < 0.6:
                        add("an set %d easing %d" % (i, rnd.randrange(0, 49)))
                    big = k == "color"
                    if rnd.random() < 0.5:
                        add("an set %d from %s" % (i, rnd.choice([0x80FF0000, 0xFF102030, 0]) if big else rnd.choice([0, 10, -90, 350, 100])))
                    if rnd.random() < 0.7:
                        add("an set %d to %s" % (i, rnd.choice([0xFF00FF00, 0x40FFFFFF, 0]) if big else rnd.choice([100, 0, 720, -30, 180, 10])))
                    if k == "rotation":
                        add("an set %d dir %d" % (i, rnd.randint(0, 3)))
                return i
            for sl in range(8):
                add("an slot %d %s %s" % (sl, " ".join(str(rnd.choice([0, 5, 100, 255, -20])) for _ in range(4)), " ".join(str(rnd.choice([0, 50, 200, 300])) for _ in range(4))))
            leaves = ["number", "number", "number", "color", "rotation", "pause", "action", "spring", "spring", "smoothed", "smoothed"]
            for _ in range(rnd.randint(1, 4)):
                if rnd.random() < 0.5:
                    an_new(rnd.choice(leaves))
                else:
                    g = an_new(rnd.choice(["seq", "seq", "par"]))
                    for _ in range(rnd.randint(1, 4)):
                        if rnd.random() < 0.2:
                            inner = an_new(rnd.choice(["seq", "par"]))
                            for _ in range(rnd.randint(1, 3)):
                                add("an add %d %d" % (inner, an_new(rnd.choice(leaves))))
                            add("an add %d %d" % (g, inner))
                        else:
                            add("an add %d %d" % (g, an_new(rnd.choice(leaves))))
            # properties a Behavior moves: each with a tree of its own, or none; and a
            # transition's animations, which move what they hold
            tree_w = []
            roots = [q for q, kd in enumerate(kinds)]
            ingroup = set()
            for line in L:
                if line.startswith("an add "):
                    ingroup.add(int(line.split()[3]))
            free = [q for q in roots if q not in ingroup]
            if rnd.random() < 0.6:
                for _ in range(rnd.randint(1, 3)):
                    w = rnd.choice([1, 1, 2, 4])
                    own = [q for q in free if kinds[q] in ("number", "spring", "smoothed", "color", "seq", "par") and (kinds[q] != "color" or w == 4)]
                    at = rnd.choice(own) if own and rnd.random() < 0.75 else -1
                    add("tr new %d %d" % (w, at))
                    tree_w.append(w)
                    j = len(tree_w) - 1
                    if at >= 0:
                        free.remove(at)
                        if kinds[at] in ("seq", "par"):
                            # what the group holds moves the property
                            for line in list(L):
                                if line.startswith("an add %d " % at):
                                    kid = int(line.split()[3])
                                    if kinds[kid] in ("number", "spring", "smoothed") or (kinds[kid] == "color" and w == 4):
                                        add("tr bind %d %d 0" % (kid, j))
                        else:
                            add("tr bind %d %d 0" % (at, j))
                    # a transition's animation and action for it
                    for q in free:
                        if rnd.random() < 0.25 and (kinds[q] in ("number", "spring", "smoothed") or (kinds[q] == "color" and w == 4)):
                            add("tr bind %d %d 1" % (q, j))
                        elif rnd.random() < 0.3 and kinds[q] == "action":
                            add("tr bind %d %d 2" % (q, j))
                    add("tr set %d %s" % (j, " ".join(str(rnd.choice([0, 10, 100])) for _ in range(w))))
            if rnd.random() < 0.15:
                add("an set %d say 1" % rnd.randrange(0, len(kinds)))
            if rnd.random() < 0.2:
                add("an set %d backward 1" % rnd.randrange(0, len(kinds)))
            settled = 0 if rnd.random() < 0.2 else 1
            at_frame = [rnd.choice([0.0, 50.0])]
            add("anim frame %.3f" % at_frame[0])
            for _ in range(rnd.randint(6, 40)):
                k = rnd.random()
                i = rnd.randrange(0, len(kinds))
                if k < 0.3:
                    add("an %s %d" % (rnd.choice(["start", "start", "start", "stop", "restart", "pause", "resume", "complete"]), i))
                elif k < 0.36:
                    sl = rnd.randrange(0, 8)
                    add("an slot %d %s %s" % (sl, " ".join(str(rnd.choice([0, 5, 100, 255, -20])) for _ in range(4)), " ".join(str(rnd.choice([0, 50, 200, 300])) for _ in range(4))))
                elif k < 0.6 and tree_w:
                    j = rnd.randrange(0, len(tree_w))
                    vals = " ".join(str(rnd.choice([0, 1, 10, 100, -40, 255, 37.25])) for _ in range(tree_w[j]))
                    kk = rnd.random()
                    if kk < 0.1:
                        add("tr set %d %s" % (j, vals))
                    elif kk < 0.3:
                        # a transition takes hold of it
                        add("tr to %d 0 0 0 1 0 %d %s" % (j, rnd.choice([-1] + list(range(len(kinds)))), vals))
                    else:
                        add("tr to %d %s %d %s %d %d -2 %s" % (j, rnd.choice([-1, -1, -1, 0, 200, 250, 16]), rnd.randrange(0, 49), rnd.choice([0, 0, 40]), rnd.choice([1, 1, 2, 0, -1]),
                                                              rnd.choice([0, 0, 2]), vals))
                else:
                    dt = rnd.choice([0.016, 0.016, 0.016, 0.008, 0.033, 0.1, 0.3, 0.0])
                    for _ in range(rnd.randint(1, 5)):
                        at_frame[0] += dt
                        add("anim frame %.3f" % at_frame[0])
                        add("an tick %s %d" % (dt, settled))
                        if tree_w:
                            add("tr step %s" % dt)
                    settled = 1
        if not no_input and rnd.random() < 0.15:
            add("pullmode 1")
        new(0, 0.5)
        for i in range(1, n):
            new(i, 0.55)
            p = rnd.randrange(0, i) if rnd.random() < 0.6 else rnd.choice([0, max(0, i - 1)])
            while kind[p] in TEXTS:   # a Text holds nothing
                p -= 1
            parent[i] = p
            kids.setdefault(p, []).append(i)
            kids[i] = []
            add("add %d %d" % (p, i))

        def size(i):
            if i in dropz and rnd.random() < 0.8:
                # a DropArea big enough to be dragged over
                for axis in "wh":
                    add("size %d %s 2 0 %s" % (i, axis, rnd.choice([60, 120, 35])))
                return
            for axis in "wh":
                k = rnd.random()
                if k < 0.5:
                    add("size %d %s 2 %s %s" % (i, axis, rnd.choice(["0", "0", "0", "0.5", "1", "0.25"]), num()))
                elif k < 0.7:
                    add("size %d %s %d 0 0" % (i, axis, rnd.randint(0, 1)))

        def texts(i):
            k = kind[i]
            def t(name, v, chance):
                if rnd.random() < chance:
                    add("t %d %s %s" % (i, name, v))
            t("text", hexs(rnd.choice(RICH if k == "richtext" else MD if k == "mdtext" else PLAIN)), 0.9)
            t("color", colour(), 0.4)
            t("pixel_size", rnd.choice([0, 12, 14, 20, 28.5, 40, 9]), 0.4)
            t("wrap", rnd.randint(0, 1), 0.4)
            t("wrap_mode", rnd.randint(0, 3), 0.2)
            t("elide", rnd.randint(0, 5), 0.3)
            t("maximum_line_count", rnd.choice([0, 1, 2, 3]), 0.2)
            t("h_align", rnd.choice([0, 1, 2, 4, 5]), 0.4)
            t("v_align", rnd.choice([0, 1, 2]), 0.25)
            t("clip", rnd.randint(0, 1), 0.1)
            t("family", rnd.choice(["-", "Arial", "Georgia", "Nothing"]), 0.2)
            t("font_weight", rnd.choice([0, 400, 700, 300, 900]), 0.15)
            t("font_bold", rnd.randint(0, 1), 0.2)
            t("font_italic", rnd.randint(0, 1), 0.2)
            t("font_strikeout", rnd.randint(0, 1), 0.08)
            t("font_underline", rnd.randint(0, 1), 0.1)
            t("capitalization", rnd.randint(0, 4), 0.12)
            t("letter_spacing", rnd.choice([0, 1, 2.5, -1]), 0.1)
            t("word_spacing", rnd.choice([0, 4, 10, -2]), 0.1)
            t("font_size_mode", rnd.randint(0, 3), 0.1)
            t("minimum_pixel_size", rnd.choice([-1, 6, 10, 30]), 0.05)
            t("padding", rnd.choice([0, 4, 8, 12.5]), 0.15)
            for side in ("left", "right", "top", "bottom"):
                t(side + "_padding", rnd.choice([0, 3, 10]), 0.04)
            t("text_style", rnd.randint(0, 3), 0.1)
            t("style_color", colour(), 0.1)
            t("line_height", rnd.choice([1, 1.5, 0.8, 30, 0]), 0.1)
            t("line_height_fixed", rnd.randint(0, 1), 0.06)
            t("link_color", colour(), 0.05)

        def images(i):
            def im(name, v, chance):
                if rnd.random() < chance:
                    add("i %d %s %s" % (i, name, v))
            im("asynchronous", rnd.randint(0, 1), 0.3)
            im("source_w", rnd.choice([0, 0, 16, 40, 100]), 0.2)
            im("source_h", rnd.choice([0, 0, 16, 40, 100]), 0.15)
            if kind[i] == "animatedimage":
                im("source", hexs(rnd.choice(GIFS + GIFS + GIFS + SOURCES[:3])), 0.95)
                im("playing", rnd.randint(0, 1), 0.15)
                im("paused", rnd.randint(0, 1), 0.1)
            else:
                im("source", "-" if rnd.random() < 0.05 else hexs(rnd.choice(SOURCES)), 0.9)
            im("fill_mode", rnd.randint(0, 6), 0.6)
            im("h_align", rnd.randint(0, 2), 0.3)
            im("v_align", rnd.randint(0, 2), 0.3)
            im("mirror_h", rnd.randint(0, 1), 0.15)
            im("mirror_v", rnd.randint(0, 1), 0.1)
            im("tint", colour(), 0.15)
            im("smooth", rnd.randint(0, 1), 0.1)
            im("mipmap", rnd.randint(0, 1), 0.1)
            if rnd.random() < 0.15:
                for name, v in (("clip_x", rnd.choice([0, 2, 5.5])), ("clip_y", rnd.choice([0, 3])), ("clip_w", rnd.choice([0, 8, 20, 500])), ("clip_h", rnd.choice([0, 8, 20, 500]))):
                    add("i %d %s %s" % (i, name, v))
            if kind[i] == "borderimage":
                for side in "ltrb":
                    im("border_" + side, rnd.choice([0, 2, 4, 8, 100]), 0.7)
                im("h_tile", rnd.randint(0, 2), 0.5)
                im("v_tile", rnd.randint(0, 2), 0.5)
            if rnd.random() < 0.6:
                add("size %d w %s" % (i, rnd.choice(["1 0 0", "0 0 0", "2 0 60", "2 0 150", "2 0.5 0"])))
                add("size %d h %s" % (i, rnd.choice(["1 0 0", "2 0 40", "2 0 90", "2 0.5 0"])))
            # no picture is left loading: what a worker has not finished is the machine's timing
            add("settle 0")
            if with_anim:
                add("wait")   # ...nor an animation's reader still moving on

        def props(i):
            k = kind[i]
            if k in IMAGES:
                images(i)
                return
            if k in TEXTS:
                texts(i)
                return
            if k in FREE:
                return
            sp = lambda: rnd.choice([0, 2, 4, 8, 10, 12.5, 16, -3])
            def p(name, v, chance):
                if rnd.random() < chance:
                    add("p %d %s %s" % (i, name, v))
            if k != "stack":
                p("spacing", sp(), 0.6)
                p("padding", sp(), 0.4)
                p("rtl", rnd.randint(0, 1), 0.2)
            p("clip", rnd.randint(0, 1), 0.1)
            if k not in ("gridlayout", "stack"):
                for side in ("left", "right", "top", "bottom"):
                    p(side + "_padding", sp(), 0.12)
            if k in ("vlayout", "hlayout"):
                p("page_len", rnd.choice([-1, 50, 120]), 0.04)
            if k == "gridlayout":
                p("columns", rnd.choice([1, 2, 2, 3, 3, 4, 5, 0, -2]), 0.85)
                p("row_spacing", sp(), 0.3)
                p("uniform", rnd.randint(0, 1), 0.12)
            if k in ("flow", "grid"):
                p("ttb", rnd.randint(0, 1), 0.3)
            if k == "grid":
                p("columns", rnd.choice([-1, 1, 2, 3, 4]), 0.6)
                p("rows", rnd.choice([-1, 1, 2, 3]), 0.4)
                p("row_spacing", sp(), 0.25)
                p("column_spacing", sp(), 0.25)
                p("h_item_align", rnd.randint(0, 2), 0.3)
                p("v_item_align", rnd.randint(0, 2), 0.3)
            if k == "stack":
                p("current", rnd.choice([0, 0, 1, 1, 2, 3, -1]), 0.7)

        def attached(i):
            # what a child of a layout writes: Layout.* and the fields every item has for it
            pk = kind.get(parent[i]) if parent[i] is not None else None
            if pk not in ("vlayout", "hlayout", "gridlayout") and rnd.random() < 0.9:
                return
            def la(name, v, chance):
                if rnd.random() < chance:
                    add("la %d %s %s" % (i, name, v))
            if rnd.random() < 0.35:
                add("f %d stretch %s" % (i, rnd.choice([0, 1, 1, 2, 3, 0.5])))
            if rnd.random() < 0.4:
                add("f %d align %d" % (i, rnd.choice([0, 1, 2, 3, 3])))
            if rnd.random() < 0.25:
                add("f %d column_span %d" % (i, rnd.choice([1, 2, 2, 3, 0, 9])))
            if rnd.random() < 0.2:
                add("f %d row_span %d" % (i, rnd.choice([1, 2, 2, 3, 0])))
            if rnd.random() < 0.55:
                return
            la("fill_w", rnd.choice([1, 1, 0, -1]), 0.5)
            la("fill_h", rnd.choice([1, 1, 0, -1]), 0.5)
            la("pref_w", rnd.choice([-1, 0, 20, 60, 140, 400]), 0.35)
            la("pref_h", rnd.choice([-1, 0, 20, 60, 140, 400]), 0.35)
            la("stretch_h", rnd.choice([-1, 0, 1, 2, 3, 5]), 0.3)
            la("stretch_v", rnd.choice([-1, 0, 1, 2, 3, 5]), 0.3)
            la("margins", rnd.choice([0, 4, 8, 12.5]), 0.25)
            for side in ("left", "right", "top", "bottom"):
                la(side + "_margin", rnd.choice([0, 3, 6, 20]), 0.1)
            la("row", rnd.choice([-1, 0, 1, 2, 4]), 0.15)
            la("column", rnd.choice([-1, 0, 1, 2, 7]), 0.15)
            la("v_align", rnd.choice([0, 1, 2, 3]), 0.25)
            la("along", rnd.choice([0, 1, 2, 3]), 0.2)
            la("center", rnd.randint(0, 1), 0.08)

        def colour():
            a = rnd.choice([255, 255, 255, 128, 0, 64])
            return a << 24 | rnd.randrange(0, 1 << 24)

        def paints(i):
            def c(name, v, chance):
                if rnd.random() < chance and kind[i] not in TEXTS:
                    add("c %d %s %s" % (i, name, v))
            c("color", colour(), 0.75)
            c("border_color", colour(), 0.4)
            c("border", rnd.choice([0, 1, 1, 2, 0.5, 0.4, 3.5, 6, 40]), 0.4)
            c("radius", rnd.choice([0, 0, 4, 8, 50, 2.5]), 0.35)
            c("border_aligned", rnd.randint(0, 1), 0.1)
            for k in ("tl", "tr", "br", "bl"):
                c("radius_" + k, rnd.choice([-1, 0, 6, 12]), 0.05)
            for k in "ltrb":
                c("border_" + k, rnd.choice([-1, 0, 1, 3]), 0.06)
            if rnd.random() < 0.12 and kind[i] not in TEXTS:
                k = rnd.choice([0, 1, 2, 2, 3, 5])
                add("grad %d %s %d %s" % (i, rnd.choice([0, 90, 180, 45, 30]), k, " ".join("%s %d" % (rnd.choice([0, 0.25, 0.5, 1, 0.8]), colour()) for _ in range(k))))
            if rnd.random() < 0.2:
                add("f %d opacity %s" % (i, rnd.choice([1, 1, 0.5, 0.25, 0, 0.99, 1.5])))
            if rnd.random() < 0.1:
                add("f %d rotation %s" % (i, rnd.choice([0, 0, 15, 90, 180, -33.3])))
            if rnd.random() < 0.1:
                add("f %d scale %s" % (i, rnd.choice([1, 1, 0.5, 2, 1.25, 0])))
            if rnd.random() < 0.08:
                add("origin %d %d" % (i, rnd.randint(0, 8)))
            if rnd.random() < 0.08:
                k = rnd.random()
                if k < 0.15:
                    add("xf %d clear" % i)
                elif k < 0.45:
                    add("xf %d rot %s %s %s %s" % (i, pos(), pos(), rnd.choice([0, 30, 90, 12.5]), rnd.choice([1, 1, -1])))
                elif k < 0.7:
                    add("xf %d scale %s %s %s %s" % (i, pos(), pos(), rnd.choice([1, 2, 0.5, -1]), rnd.choice([1, 2, 0.5])))
                else:
                    add("xf %d move %s %s" % (i, pos(), pos()))
            if rnd.random() < 0.15:
                add("f %d z %s" % (i, rnd.choice([0, 1, -1, 2, -2, 0.5])))
            if rnd.random() < 0.1:
                add(("b %d clip %d" if kind[i] in FREE or kind[i] in IMAGES else "t %d clip %d" if kind[i] in TEXTS else "p %d clip %d") % (i, rnd.randint(0, 1)))
            if rnd.random() < 0.05:
                add("static %d" % i)

        def fields(i):
            if rnd.random() < 0.6:
                add("f %d x %s" % (i, pos()))
            if rnd.random() < 0.6:
                add("f %d y %s" % (i, pos()))
            if rnd.random() < 0.15:
                add("f %d %s %s" % (i, rnd.choice(["min_w", "min_h"]), rnd.choice([0, 10, 50, 300])))
            if rnd.random() < 0.12:
                add("f %d %s %s" % (i, rnd.choice(["max_w", "max_h"]), rnd.choice([5, 30, 120, 1e30])))
            if rnd.random() < 0.08:
                add("f %d %s %s" % (i, rnd.choice(["implicit_w", "implicit_h"]), rnd.choice([-1, 0, 25, 77])))
            if rnd.random() < 0.08:
                add("b %d visible %d" % (i, rnd.randint(0, 1)))
            if rnd.random() < 0.03:
                add("b %d no_layout 1" % i)
            if rnd.random() < 0.08:
                add("mirror %d %d" % (i, rnd.choice([-1, 0, 1, 1])))
            if rnd.random() < 0.08:
                add("b %d mirror_children %d" % (i, rnd.randint(0, 1)))
            if rnd.random() < 0.03 and kind[i] in FREE:
                add("b %d popup_content 1" % i)
            if kind[i] in TEXTS and rnd.random() < 0.5:
                # a text is as big as its string unless it is given a width
                add("size %d w %s" % (i, rnd.choice(["1 0 0", "1 0 0", "0 0 0", "2 0 60", "2 0 150", "2 0.5 0"])))
                add("size %d h %s" % (i, rnd.choice(["1 0 0", "1 0 0", "1 0 0", "2 0 40", "2 0 18"])))
            if rnd.random() < 0.12:
                add("f %d %s %s" % (i, rnd.choice(["max_w", "max_h"]), rnd.choice([30, 80, 120, 250])))

        anchored, targets = set(), set()

        def anchors(i):
            p = parent[i]
            if p is None or rnd.random() < 0.45:
                return
            anchored.add(i)
            sib = [k for k in kids[p] if k != i]
            horizontal, vertical = [0, 1, 2], [3, 4, 5, 6]
            hlines, vlines = [1, 2, 3], [4, 5, 6, 7]
            for _ in range(rnd.randint(1, 4)):
                edge = rnd.randrange(0, 7)
                k = rnd.random()
                if k < 0.6 or not sib:
                    target = p if rnd.random() < 0.85 else -2
                elif k < 0.95:
                    target = rnd.choice(sib)
                else:
                    target = -1
                line = rnd.choice(hlines if edge in horizontal else vlines)
                if rnd.random() < 0.04:
                    line = rnd.randrange(0, 8)   # a line of the other axis, or none
                add("anchor %d %d %d %d" % (i, edge, target, line))
                if target >= 0:
                    targets.add(target)
            for _ in range(rnd.randint(0, 3)):
                which = rnd.randrange(0, 9)
                add("am %d %d %s" % (i, which, rnd.randint(0, 1) if which == 8 else rnd.choice([0, 4, 8, 12, 20, -6, 2.5])))
            if rnd.random() < 0.04:
                add("motion %d %d %s 5 6 30 40" % (i, rnd.randint(0, 1), rnd.choice([0, 0.25, 0.5, 1])))

        if not no_input and rnd.random() < 0.5:
            boxes = [j for j in range(n) if kind[j] in ("item", "rect")]
            for _ in range(rnd.randint(1, 3)):
                if boxes:
                    add("shortcut %d %s %d %d" % (rnd.choice(boxes), rnd.choice(SEQS), rnd.choice([0, 0, 1]), rnd.choice([1, 1, 0])))
                    nshort[0] += 1
        if dropz:
            DKEYS = ["-", "-", "a", "b", "a,b", "c"]
            for q in range(len(dropz)):
                if rnd.random() < 0.5:
                    add("dropset %d keys %s" % (q, rnd.choice(DKEYS)))
                if rnd.random() < 0.45:
                    # what its handlers say: two bits for entered (0), moved (4), dropped (6)
                    add("dropset %d say %d" % (q, rnd.choice([1, 2, 3, 0]) | rnd.choice([0, 0, 1, 2, 3]) << 4 | rnd.choice([0, 0, 1, 2, 3]) << 6))
            for _ in range(rnd.randint(1, 3)):
                it = rnd.randrange(0, n)
                if it not in draggers:
                    draggers.append(it)
                    add("dattach %d %s %s %d %d %d %s" % (it, rnd.choice([0, 0, 5, -3]), rnd.choice([0, 0, 8]), rnd.choice([0, 0, 2, 1]),
                                                      rnd.choice([7, 7, 3, 2, 1, 0]), rnd.choice([2, 2, 1, 4]), rnd.choice(DKEYS)))
        if views and rnd.random() < 0.7:
            # bars on the views: attached, or written in a plain box of their own
            boxes = [j for j in range(n) if kind[j] in ("item", "rect")]
            for v in views:
                for vertical in (1, 0):
                    if rnd.random() < (0.6 if vertical else 0.25):
                        holder = rnd.choice(boxes) if boxes and rnd.random() < 0.2 else -1
                        add("bar %d %d %d %d %d" % (v, vertical, 1 if rnd.random() < 0.2 else 0, rnd.choice([0, 0, 0, 2, 1]), holder))
                        for field, values, odds in (("min", [0.3, 0.02], 0.3), ("padding", [0, 5], 0.2), ("linger", [50, 1000], 0.3), ("fade", [0, 600], 0.3),
                                                    ("hover", [1], 0.3), ("active", [1], 0.1), ("interactive", [0], 0.1), ("track", [90], 0.3)):
                            if rnd.random() < odds:
                                add("bset %d %s %s" % (nbars[0], field, rnd.choice(values)))
                        barred.append(n + nshort[0] + nbars[0])
                        nbars[0] += 1
        for i in range(n):
            size(i)
            fields(i)
            anchors(i)
            props(i)
            attached(i)
            if not no_paint:
                paints(i)
            if not no_input and rnd.random() < 0.35:
                add("tap %d %d %d %s" % (i, rnd.choice([0, 0, 0, 1, 2, 3]), rnd.randint(0, 1), rnd.choice([-1, -1, 0, 200, 800])))
                if rnd.random() < 0.1:
                    add("hset %d margin %s" % (ntaps[0], rnd.choice([4, 12, -3])))
                ntaps[0] += 1
            if not no_input:
                # focus: stops of the tab chain, scopes, Keys, KeyNavigation
                if rnd.random() < 0.35:
                    add("fset %d tab 1" % i)
                    stops.append(i)
                if kind[i] == "item" and rnd.random() < 0.25:
                    add("fset %d scope 1" % i)
                if rnd.random() < 0.05:
                    add("fset %d within 1" % i)
                if rnd.random() < 0.3:
                    add("keys %d %d %d" % (i, rnd.choice([0, 0, 0, 1]), rnd.choice([0, 1, 2, 3, 8, 16, 0x8000, 0x8004, 9])))
                    keyed.append(i)
                    for _ in range(rnd.choice([0, 0, 1, 2])):
                        add("keyfor %d %d" % (i, rnd.choice(KEYS)))
                    if i > 0 and rnd.random() < 0.3:
                        add("kset %d forward %d" % (i, rnd.randrange(0, i)))
                    if rnd.random() < 0.08:
                        add("kset %d enabled 0" % i)
                if i > 0 and rnd.random() < 0.25:
                    for _ in range(rnd.randint(1, 3)):
                        add("keynav %d %d %d" % (i, rnd.randrange(0, 6), rnd.randrange(0, i + 1)))
                    if rnd.random() < 0.3:
                        add("keynav %d 6 1" % i)
                if rnd.random() < 0.3:
                    add("focus %d 1" % i)
            if i in views:
                # most views are a fixed box with more inside than fits, so a drag scrolls it
                if rnd.random() < 0.75:
                    add("size %d w 2 0 %s" % (i, rnd.choice([120, 200, 260])))
                    add("size %d h 2 0 %s" % (i, rnd.choice([90, 160, 240])))
                    add("flset %d ch %s" % (i, rnd.choice([900, 2500, 6000])))
                    if rnd.random() < 0.4:
                        add("flset %d cw %s" % (i, rnd.choice([700, 3000])))
                for field, values, odds in (("cw", [300, 900, 40], 0.1), ("ch", [700, 1500, 60], 0.1), ("bounds", [0, 1, 2], 0.4), ("direction", [1, 2, 3], 0.3),
                                            ("friction", [3, 8], 0.15), ("flip", [1], 0.1), ("pull", [1], 0.3), ("handoff", [1], 0.15), ("pulltop", [1], 0.05),
                                            ("decel", [0, 4000], 0.1), ("interactive", [0], 0.05), ("padding", [6], 0.2), ("buttons", [0, 3], 0.1)):
                    if rnd.random() < odds:
                        add("flset %d %s %s" % (i, field, rnd.choice(values)))
            if i in areas:
                for field, values, odds in (("hover", [1], 0.5), ("buttons", [3, 2, 255], 0.2), ("prevent", [1], 0.15), ("keep", [1, 2, 3], 0.15),
                                            ("propagate", [1], 0.25), ("hold", [0, 200, 800], 0.3), ("cursor", [2, 13], 0.2), ("filter", [1], 0.2),
                                            ("refuse", [1, 4, 8, 16, 5, 12], 0.25)):
                    if rnd.random() < odds:
                        add("aset %d %s %s" % (i, field, rnd.choice(values)))
                if i > 0 and rnd.random() < 0.7:
                    # (a target only among the plain boxes, which place children by x and y)
                    free = [j for j in range(1, i + 1) if kind[j] in ("item", "rect") and kind[parent[j]] in ("item", "rect")]
                    if free:
                        add("aset %d target %d" % (i, rnd.choice(free)))
                        for field, values, odds in (("axis", [1, 2], 0.4), ("minx", [0], 0.2), ("maxx", [60], 0.2), ("threshold", [0, 25], 0.3), ("smoothed", [0], 0.3)):
                            if rnd.random() < odds:
                                add("aset %d %s %s" % (i, field, rnd.choice(values)))
            if not no_input and rnd.random() < 0.18:
                target = i if kind[i] in ("item", "rect") and i > 0 and kind[parent[i]] in ("item", "rect") and rnd.random() < 0.6 else -1
                lo, hi = rnd.choice([(0.0001, 1e6), (0.0001, 1e6), (0.5, 2), (1, 1.5)])
                rlo, rhi = rnd.choice([(-1e6, 1e6), (-1e6, 1e6), (-30, 45)])
                add("pinchh %d %d %d %d %s %s %s %s" % (i, rnd.choice([2, 2, 2, 1, 3]), rnd.choice([2, 2, 3]), target, lo, hi, rlo, rhi))
                pinches.append(i)
                ntaps[0] += 1
            if not no_input and rnd.random() < 0.2:
                add("hoverh %d" % i)
                if rnd.random() < 0.3:
                    add("hset %d cursor %d" % (ntaps[0], rnd.choice([2, 13, 17])))
                ntaps[0] += 1
            if not no_input and rnd.random() < 0.15:
                add("wheelh %d %d %d %d" % (i, rnd.randint(0, 1), rnd.randint(0, 1), rnd.choice([-33554432, -33554432, 0, 67108864])))
                ntaps[0] += 1
            if not no_input and rnd.random() < 0.2:
                # (a target only among the plain boxes, which place children by x and y)
                target = i if kind[i] in ("item", "rect") and i > 0 and kind[parent[i]] in ("item", "rect") and rnd.random() < 0.5 else -1
                lo, hi = rnd.choice([(-1e30, 1e30), (-1e30, 1e30), (0, 120), (40, 10)])
                add("dragh %d %d %d %s %d %s %s" % (i, rnd.choice([1, 1, 0]), rnd.choice([1, 1, 0]), rnd.choice([-1, -1, 0, 30]), target, lo, hi))
                aims.append(i)
                ntaps[0] += 1
        box = lambda: "%s %s %s" % (rnd.choice([320, 360, 411.5, 800, 0, 1e30]), rnd.choice([480, 640, 731.25, 0, 1e30]), rnd.choice([1, 1, 2, 2.625, 3]))
        b = box()
        add("%s 0 %s" % (rnd.choice(["layout", "layout", "arrange"]), b))
        add("dump")

        clock = [0.0]
        ptime = [0.0]
        down = {}

        def pointer(b):
            # a few pointer events at times that make taps, double taps, long presses and drags
            if no_paint or with_anim:
                return
            w, h, sc = [float(v) for v in b.split()]
            w, h = min(w, 900.0), min(h, 900.0)
            route = lambda: add("route 0 %s %.3f" % (b, ptime[0]))
            # something dragged over the DropAreas and let go, or another app's drag
            if dropz and not down and rnd.random() < 0.7:
                def dtick():
                    ptime[0] += 0.016
                    route()
                    add("ftick 0 %s 0.016 %.3f" % (b, ptime[0]))
                    if rnd.random() < 0.2:
                        add("layout 0 %s" % b)
                spot = lambda: "%d %s %s" % (rnd.choice(list(range(len(dropz))) + [-1]), rnd.choice([1, 4, 10, 30, -5, 200]), rnd.choice([1, 3, 8, 25, -4, 150]))
                for _ in range(rnd.randint(1, 3)):
                    if draggers and rnd.random() < 0.65:
                        it = rnd.choice(draggers)
                        add("daim %d %s" % (it, spot()))
                        add("dactive %d 1" % it)
                        dtick()
                        for _ in range(rnd.randint(0, 5)):
                            k = rnd.random()
                            if k < 0.6:
                                add("daim %d %s" % (it, spot()))
                            elif k < 0.75:
                                add("mods %d" % rnd.choice([0, 0x04000000, 0x02000000, 0x06000000, 0x08000000]))
                            elif k < 0.85 and len(draggers) > 1:
                                add("dactive %d 1" % rnd.choice(draggers))
                            dtick()
                        add(rnd.choice(["ddrop %d", "ddrop %d", "ddrop %d", "dcancel %d", "dactive %d 0"]) % it)
                        if rnd.random() < 0.1:
                            add("dactive %d 1" % it)
                        dtick()
                        dtick()
                        add("mods 0")
                    else:
                        if rnd.random() < 0.4:
                            add("ext actions %d %d" % (rnd.choice([7, 3, 1, 2, 4, 0]), rnd.choice([0, 0, 0x04000000, 0x02000000, 0x08000000])))
                        add("ext enter " + spot())
                        dtick()
                        for _ in range(rnd.randint(0, 4)):
                            k = rnd.random()
                            if k < 0.5:
                                add("ext move " + spot())
                            elif k < 0.7:
                                add("ext over " + spot())
                            elif k < 0.85:
                                add("ext actions %d %d" % (rnd.choice([7, 3, 1, 2, 4]), rnd.choice([0, 0x04000000, 0x02000000, 0x08000000])))
                            dtick()
                        if rnd.random() < 0.75:
                            add("ext drop %s %d %s" % (spot(), rnd.choice([0, 1, 3]), rnd.choice(["-", "hello", "-"])))
                        else:
                            add("ext leave")
                        dtick()
                        dtick()
                        add("ext actions 7 0")
            # a view dragged, thrown, wheeled, written to, and ticked until it has come to rest
            if views and not down and rnd.random() < 0.8:
                it = rnd.choice(views)
                frame_dt = rnd.choice([0.016, 0.016, 0.016, 0.008, 0.033, 0.1])
                def ftick(nframes):
                    for _ in range(nframes):
                        ptime[0] += frame_dt
                        route()
                        add("ftick 0 %s %s %.3f" % (b, frame_dt, ptime[0]))
                        if rnd.random() < 0.15:
                            add("layout 0 %s" % b)
                k = rnd.random()
                if k < 0.55:
                    pid = rnd.choice([1, 1, 1, 2])
                    add("apress %d %d %s %s %.3f" % (pid, it, rnd.choice([0, 5, -8]), rnd.choice([0, 4, -6]), ptime[0]))
                    ftick(1)
                    ox = oy = 0
                    sx, sy = rnd.choice([(0, -18), (0, 22), (0, -45), (16, 0), (-25, 3), (9, -14), (0, 3), (0, -30), (0, 60), (0, 35)])
                    for _ in range(rnd.randint(1, 8)):
                        ox += sx + rnd.choice([0, 1, -2])
                        oy += sy + rnd.choice([0, 2, -1])
                        add("amove %d %d %s %s %.3f" % (pid, it, ox, oy, ptime[0] + frame_dt))
                        ftick(1)
                    if rnd.random() < 0.25:
                        ptime[0] += 0.3   # held still before it lifts: no throw
                    if rnd.random() < 0.92:
                        add("arelease %d %d %s %s %.3f" % (pid, it, ox, oy, ptime[0] + frame_dt))
                    else:
                        add("pcancel %.3f" % ptime[0])
                    ftick(rnd.choice([2, 6, 20, 60]))
                    if rnd.random() < 0.3:
                        # caught while it coasts
                        add("apress 1 %d 0 0 %.3f" % (it, ptime[0]))
                        ftick(2)
                        add("arelease 1 %d 0 0 %.3f" % (it, ptime[0] + frame_dt))
                        ftick(4)
                elif k < 0.65 and barred:
                    # a bar taken hold of and dragged along
                    bar = rnd.choice(barred)
                    ftick(2)
                    add("apress 1 %d %s %s %.3f" % (bar, rnd.choice([0, 0, 2]), rnd.choice([0, 30, -20, 0]), ptime[0]))
                    ftick(1)
                    oy = 0
                    for _ in range(rnd.randint(1, 5)):
                        oy += rnd.choice([10, 25, -15, 40])
                        add("amove 1 %d %s %s %.3f" % (bar, rnd.choice([0, 3]), oy, ptime[0] + frame_dt))
                        ftick(1)
                    add("arelease 1 %d 0 %s %.3f" % (bar, oy, ptime[0] + frame_dt))
                    ftick(rnd.choice([2, 10, 45]))
                    if rnd.random() < 0.4:
                        add("hover %s %s %.3f" % (rnd.choice([5, 150, 255]), rnd.choice([5, 80, 150]), ptime[0]))
                        ftick(2)
                elif k < 0.75:
                    for _ in range(rnd.randint(1, 4)):
                        add("awheel %d %s %s %.3f" % (it, rnd.choice([0, 0, 1, -1]), rnd.choice([-1, -1, 1, -3, 0.5]), ptime[0]))
                        ftick(rnd.choice([1, 3]))
                else:
                    field = rnd.choice(["x", "y", "y", "offset", "shift", "refreshing", "ch", "cw"])
                    add("flset %d %s %s" % (it, field, rnd.choice([0, 1, 40, 250, 5000, -30])))
                    ftick(rnd.choice([1, 4, 12]))
            # keys: the tab chain, the arrows, letters that are shortcuts, Escape; focus asked for
            if (stops or keyed or nshort[0]) and rnd.random() < 0.7:
                for _ in range(rnd.randint(1, 6)):
                    k = rnd.random()
                    if k < 0.2:
                        add("force %d" % rnd.randrange(0, n))
                    elif k < 0.3:
                        add("focus %d %d" % (rnd.randrange(0, n), rnd.randint(0, 1)))
                    elif k < 0.35 and nshort[0]:
                        add("sset %d %d" % (rnd.randrange(0, nshort[0]), rnd.randint(0, 1)))
                    else:
                        key = rnd.choice(KEYS + [0x01000001, 0x01000001, 0x01000001])
                        mods = rnd.choice([0, 0, 0, 0x02000000, 0x04000000, 0x04000000, 0x20000000])
                        rep = 1 if rnd.random() < 0.1 else 0
                        add("key 1 %d %d - %d" % (key, mods, rep))
                        if rnd.random() < 0.8:
                            if rnd.random() < 0.3:
                                route()
                            add("key 0 %d %d - 0" % (key, mods))
                    ptime[0] += rnd.choice([0.016, 0.1, 0.4, 2.0])
                    if rnd.random() < 0.7:
                        route()
                route()
            # two or three fingers on something that pinches: spread, turned, one lifted, the rest
            if pinches and not down and rnd.random() < 0.5:
                it = rnd.choice(pinches)
                fingers = rnd.choice([2, 2, 2, 3])
                at = {}
                for k in range(fingers):
                    ptime[0] += rnd.choice([0.0, 0.016, 0.05])
                    at[4 + k] = [rnd.choice([-12, -4, 6, 15]) + 9 * k, rnd.choice([-8, 0, 5, 11]) - 6 * k]
                    add("apress %d %d %s %s %.3f" % (4 + k, it, at[4 + k][0], at[4 + k][1], ptime[0]))
                    if rnd.random() < 0.5:
                        route()
                route()
                for _ in range(rnd.randint(1, 6)):
                    ptime[0] += 0.016
                    for k in list(at):
                        if rnd.random() < 0.8:
                            at[k][0] += rnd.choice([0, 3, -5, 9, -14, 22])
                            at[k][1] += rnd.choice([0, 2, -4, 8, -11, 17])
                            add("amove %d %d %s %s %.3f" % (k, it, at[k][0], at[k][1], ptime[0]))
                    route()
                    if len(at) > 1 and rnd.random() < 0.15:
                        k = rnd.choice(list(at))
                        add("arelease %d %d %s %s %.3f" % (k, it, at[k][0], at[k][1], ptime[0]))
                        del at[k]
                        route()
                for k in list(at):
                    ptime[0] += 0.016
                    add("arelease %d %d %s %s %.3f" % (k, it, at[k][0], at[k][1], ptime[0]))
                    if rnd.random() < 0.5:
                        route()
                route()
            # a press aimed at something that listens, dragged off it in steps, and let go
            if aims and not down and rnd.random() < 0.5:
                it = rnd.choice(aims)
                pid = rnd.choice([1, 1, 2])
                ptime[0] += 0.05
                add("apress %d %d %s %s %.3f" % (pid, it, rnd.choice([0, 0, 3, -2]), rnd.choice([0, 0, 1]), ptime[0]))
                route()
                ox = oy = 0
                for _ in range(rnd.randint(0, 5)):
                    ptime[0] += rnd.choice([0.016, 0.016, 0.03, 0.5])
                    ox += rnd.choice([0, 6, 14, -9, 30, 30])
                    oy += rnd.choice([0, 0, 5, 12, -7, 40])
                    add("amove %d %d %s %s %.3f" % (pid, it, ox, oy, ptime[0]))
                    route()
                ptime[0] += rnd.choice([0.016, 0.03, 0.4])
                if rnd.random() < 0.9:
                    add("arelease %d %d %s %s %.3f" % (pid, it, ox, oy, ptime[0]))
                else:
                    add("pcancel %.3f" % ptime[0])
                route()
            for _ in range(rnd.randint(1, 5)):
                k = rnd.random()
                ptime[0] += rnd.choice([0.01, 0.016, 0.05, 0.1, 0.3, 0.5, 1.0])
                pid = rnd.choice([1, 1, 1, 2, 2, 3])
                x, y = round(rnd.uniform(-5, w + 5), 1), round(rnd.uniform(-5, h + 5), 1)
                # pointer 2 is the mouse: it hovers between its presses, and has a wheel
                m = "m" if pid == 2 else "p"
                if pid == 2 and pid not in down and k < 0.45:
                    j = rnd.random()
                    if j < 0.6:
                        add("hover %s %s %.3f" % (x, y, ptime[0]))
                    elif j < 0.7:
                        add("leave %.3f" % ptime[0])
                    elif j < 0.78:
                        add("mods %d" % rnd.choice([0, 67108864, 33554432]))
                    else:
                        add("wheel %s %s %s %s %.3f" % (x, y, rnd.choice([0, 0, 1, -0.5]), rnd.choice([1, -1, 0.25, 0]), ptime[0]))
                elif pid not in down and k < 0.9:
                    add("%spress %d %s %s %.3f" % ("m" if m == "m" else "", pid, x, y, ptime[0]))
                    down[pid] = (x, y)
                    if rnd.random() < 0.15:
                        # held where it is: a press and hold
                        route()
                        ptime[0] += rnd.choice([0.25, 0.45, 0.9])
                elif pid in down and k < 0.5:
                    px, py = down[pid]
                    far = rnd.random() < 0.5
                    nx, ny = (x, y) if far else (px + rnd.choice([0, 1, -2, 3, 12, -20]), py + rnd.choice([0, 2, -1, 15]))
                    add("%smove %d %s %s %.3f" % (m, pid, nx, ny, ptime[0]))
                    down[pid] = (nx, ny)
                    if rnd.random() < 0.5:
                        # ...and on a little, soon after: a drag has a speed
                        route()
                        ptime[0] += 0.016
                        nx, ny = nx + rnd.choice([4, -9, 14]), ny + rnd.choice([3, -6, 11])
                        add("%smove %d %s %s %.3f" % (m, pid, nx, ny, ptime[0]))
                        down[pid] = (nx, ny)
                elif pid in down and k < 0.93:
                    px, py = down.pop(pid)
                    add("%srelease %d %s %s %.3f" % (m, pid, px, py, ptime[0]))
                    m = "p" if rnd.random() < 0.0 else m
                    if rnd.random() < 0.5:
                        # ...and again at once, where it lifted: a double tap
                        route()
                        ptime[0] += rnd.choice([0.05, 0.1, 0.6])
                        add("%spress %d %s %s %.3f" % ("m" if m == "m" else "", pid, px, py, ptime[0]))
                        route()
                        ptime[0] += 0.03
                        add("%srelease %d %s %s %.3f" % (m, pid, px, py, ptime[0]))
                elif k > 0.97:
                    add("pcancel %.3f" % ptime[0])
                    down.clear()
                if rnd.random() < 0.8:
                    route()
            route()

        def renders():
            if no_paint:
                return
            if with_anim and any(k == "animatedimage" for k in kind.values()):
                # the animations move on: ticks on the frame clock, a frame or part of one apart
                for _ in range(rnd.randint(1, 4)):
                    clock[0] += rnd.choice([0.016, 0.05, 0.1, 0.11, 0.3, 1.5])
                    add("atick 0 %.3f" % clock[0])
                if rnd.random() < 0.15:
                    t = rnd.choice([j for j in kind if kind[j] == "animatedimage"])
                    add("i %d frame %d" % (t, rnd.choice([0, 1, 2, 5, 30, -1])))
                    add("atick 0 %.3f" % clock[0])
                add("dump")
            for _ in range(rnd.choice([1, 1, 2, 3, 4, 6])):
                add("render 0 %s" % b)

        if not no_paint and rnd.random() < 0.15:
            add("paint_check 1")
        renders()
        for _ in range(rnd.randint(2, 10)):
            k = rnd.random()
            i = rnd.randrange(0, n)
            if k < 0.45 and not no_paint and rnd.random() < 0.45:
                before = len(L)
                paints(i)
                # as generated code marks what it wrote; now and then a write goes unmarked
                if len(L) > before and rnd.random() < 0.93:
                    add("%s %d" % (rnd.choice(["repaint", "repaint", "repaint", "relayout"]), i))
            elif k < 0.45:
                before = len(L)
                rnd.choice([size, fields, fields, anchors] if only_items else [size, fields, fields, anchors, props, props, attached, attached])(i)
                if len(L) > before:
                    add("relayout %d" % i)
            elif k < 0.55:
                add("%s %d" % (rnd.choice(["rearrange", "repaint", "relayout"]), i))
            elif k < 0.62:
                # Only what the compiler lets a ParentChange move: an item nothing is
                # anchored to and that follows nothing (an anchor names a sibling or the
                # parent, and would name neither afterwards), into a container that is not
                # itself or under it.
                to = rnd.randrange(0, n)
                under, x = False, to
                while x is not None:
                    under = under or x == i
                    x = parent[x]
                if i != 0 and not under and to != parent[i] and i not in anchored and i not in targets and kind[to] in FREE and kind[parent[i]] in FREE:
                    at = rnd.randint(-1, 3)
                    add("move %d %d %d" % (i, to, at))
                    kids[parent[i]].remove(i)
                    parent[i] = to
                    kids[to].insert(len(kids[to]) if at < 0 or at >= len(kids[to]) else at, i)
            elif k < 0.66:
                add("relayout_all")
            elif k < 0.70:
                add("incremental %d" % rnd.randint(0, 1))
                if not no_paint:
                    add(rnd.choice(["repaint_all", "invalidate", "paint_caching %d" % rnd.randint(0, 1), "dynamic %d" % rnd.randint(0, 1), "paint_check %d" % rnd.randint(0, 1)]))
            elif k < 0.76:
                b = box()
                if not no_image:
                    add(rnd.choice(["cache", "cache", "tick 0", "budget %d" % rnd.choice([0, 20000, 300000, 64 << 20])]))
            elif k < 0.82:
                add("implicit %d" % i)
            # where the links are, as they were last painted: along the first lines
            for t in range(n):
                if kind[t] in ("richtext", "mdtext") and rnd.random() < 0.3:
                    for x in (3, 8, 13, 18, 24, 31, 40, 52, 70, 95):
                        add("link %d %s %s" % (t, x, rnd.choice([3, 6, 10, 16, 26])))
            add("layout 0 %s" % b)
            if rnd.random() < 0.5:
                add("check 0 %s" % b)
            add("dump")
            renders()
            if ntaps[0] and not no_input:
                if rnd.random() < 0.1:
                    add("hset %d enabled %d" % (rnd.randrange(0, ntaps[0]), rnd.randint(0, 1)))
                pointer(b)
        name = os.path.join(out, "u%04d.txt" % s)
        with open(name, "w", newline="\n") as f:
            f.write("\n".join(L) + "\n")
        names.append(name)
    with open(os.path.join(out, "list.txt"), "w", newline="\n") as f:
        f.write("\n".join(names) + "\n")
    print("%d scripts" % count)


if __name__ == "__main__":
    main()
