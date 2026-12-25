#!/usr/bin/env python3
"""Carries DIL's third controls review of 2026-12-25 over: the three-way merge of the files
it touched (from the DIL commit before it, as carry.py --base does), the conflicts, the new
native bodies written in Rust, and the two new files (focus_ring.dil,
time_picker_dialog.dil). Run once, from the repo root.

    python tools/controls-dev/carry_1225c.py [--dil <path to the dil repo>]
"""
import io
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
DIL_REPO = os.path.normpath(os.path.join(ROOT, "..", "dil"))
if "--dil" in sys.argv:
    DIL_REPO = sys.argv[sys.argv.index("--dil") + 1]
BASE = "4563a38"   # the DIL commit controls/ was level with before the reviews of 2026-12-25

CONFLICT = re.compile(r"<<<<<<< rdil\n(.*?)=======\n(.*?)>>>>>>> dil-now\n", re.S)

FILES = """common/dialog common/combo_box common/range_slider common/spin_box common/file_dialog
common/folder_dialog common/tool_tip common/dial common/split_view common/page_indicator common/menu_item
common/tab_bar common/autocomplete_field common/date_picker common/date_picker_year
common/date_picker_dialog common/editable_tool_bar common/segmented_button common/button_base
common/tool_button common/delay_button common/slider common/picker_slider
common/saturation_lightness_picker common/time_picker common/text_area common/popup common/menu
common/bottom_sheet common/tumbler common/swipe_view common/tab_button common/navigation_item
common/code_view common/drawer
simple/theme material/theme material2/theme materialp/theme materialyou/theme cupertino/theme
fluent/theme neu/theme simple/switch_indicator cupertino/check_indicator cupertino/radio_indicator
neu/button_background neu/progress_track neu/neu_cap materialyou/progress_track material/state_layer
material2/state_layer materialp/state_layer materialyou/state_layer""".split()
NEW = ["common/focus_ring", "common/time_picker_dialog"]


def lf(b):
    return b.replace(b"\r\n", b"\n")


def merge():
    for rel in FILES:
        rel += ".dil"
        name = "dil/controls/" + rel
        ours_path = os.path.join(ROOT, "controls", rel.replace("/", os.sep))
        base = lf(subprocess.run(["git", "show", BASE + ":" + name], cwd=DIL_REPO, capture_output=True, check=True).stdout)
        theirs = lf(open(os.path.join(DIL_REPO, name.replace("/", os.sep)), "rb").read())
        raw = open(ours_path, "rb").read()
        crlf = b"\r\n" in raw
        with tempfile.TemporaryDirectory() as tmp:
            paths = []
            for tag, data in (("ours", lf(raw)), ("base", base), ("theirs", theirs)):
                p = os.path.join(tmp, tag)
                open(p, "wb").write(data)
                paths.append(p)
            merged = subprocess.run(["git", "merge-file", "-p", "-L", "rdil", "-L", "dil-base", "-L", "dil-now"] + paths,
                                    capture_output=True).stdout
        open(ours_path, "wb").write(merged.replace(b"\n", b"\r\n") if crlf else merged)
    for rel in NEW:
        rel += ".dil"
        data = lf(open(os.path.join(DIL_REPO, "dil", "controls", rel.replace("/", os.sep)), "rb").read())
        open(os.path.join(ROOT, "controls", rel.replace("/", os.sep)), "wb").write(data)


class Patch:
    def __init__(self, rel):
        self.path = os.path.join(ROOT, "controls", rel.replace("/", os.sep))

    def __enter__(self):
        raw = io.open(self.path, encoding="utf-8", newline="").read()
        self.crlf = "\r\n" in raw
        self.text = raw.replace("\r\n", "\n")
        return self

    def rep(self, old, new, count=1):
        found = self.text.count(old)
        if found != count:
            raise SystemExit("%s: %d matches (wanted %d) of:\n%s" % (self.path, found, count, old))
        self.text = self.text.replace(old, new)

    def conflicts(self, *with_):
        """Each conflict, in order, replaced: "ours", "theirs" or the text to put."""
        found = CONFLICT.findall(self.text)
        if len(found) != len(with_):
            raise SystemExit("%s: %d conflicts (wanted %d)" % (self.path, len(found), len(with_)))
        it = iter(with_)

        def put(m):
            w = next(it)
            return m.group(1) if w == "ours" else m.group(2) if w == "theirs" else w
        self.text = CONFLICT.sub(put, self.text)

    def __exit__(self, kind, value, trace):
        if kind is None:
            assert "<<<<<<<" not in self.text and ">>>>>>>" not in self.text, self.path
            assert "dil::" not in re.sub(r"//[^\n]*", "", self.text), self.path
            assert "#include" not in self.text, self.path
            out = self.text.replace("\n", "\r\n") if self.crlf else self.text
            io.open(self.path, "w", encoding="utf-8", newline="").write(out)
        return False


# ---- the wheel's whole steps: dil::wheel_steps there, rdil_ui::input::wheel_steps here ----
WHEEL_CPP = """    function dil_wheelSteps(notches: real) -> int native {
        double acc_ = self.dil_wheelAcc();
        const int n_ = dil::wheel_steps(acc_, notches);
        self.set_dil_wheelAcc(acc_);
        return n_;
    }
"""
WHEEL_DIL = """    function dil_wheelSteps(notches: real) -> int {
        if (control.dil_wheelAcc > 0) != (notches > 0) { control.dil_wheelAcc = 0 }
        control.dil_wheelAcc += notches
        let n: int = control.dil_wheelAcc > 0 ? Math.floor(control.dil_wheelAcc + 0.0001)
                                              : Math.ceil(control.dil_wheelAcc - 0.0001)
        control.dil_wheelAcc -= n
        return n
    }
"""
WHEEL_RUST = """    function dil_wheelSteps(notches: real) -> int native {
        let (n, acc) = rdil_ui::input::wheel_steps(self.dil_wheel_acc_(), notches);
        self.set_dil_wheel_acc_(acc);
        return n;
    }
"""
INPUT_INCLUDE = """native {
#include "dil/runtime/dil_input.h"
}

"""

# ---- how a popup stands and closes: dil::popup_policy there, rdil_ui::popup::policy here ----
RESCRIM_OLD = """        let (me, modal) = (self.dil_root_item(), self.modal());
        let scrim = rdil_ui::popup::scrim_color(self.scrim_color(), self.scrim_opacity(), self.dim());
        // ...and how it may be closed: a closePolicy written while it is up
        // was not heard until it opened again (controls review 2026-12-25).
        let on_press = self.close_on_press_outside() && (self.close_policy() & 15) != 0;
        let on_escape = self.close_on_escape() && (self.close_policy() & 16) != 0;
        let p = rdil_ui::popup::popup_of(self.cx(), me);
        p.modal = modal;
        p.scrim = scrim;
        p.dismiss_on_press = on_press;
        p.close_on_escape = on_escape;
"""
RESCRIM_NEW = """        let me = self.dil_root_item();
        let (modal, scrim, opacity, dim) = (self.modal(), self.scrim_color(), self.scrim_opacity(), self.dim());
        let (on_press, on_escape, policy) = (self.close_on_press_outside(), self.close_on_escape(), self.close_policy());
        // ...and how it may be closed: a closePolicy written while it is up
        // was not heard until it opened again (controls review 2026-12-25).
        let p = rdil_ui::popup::popup_of(self.cx(), me);
        rdil_ui::popup::policy(p, modal, scrim, opacity, dim, on_press, on_escape, policy);
"""
OPEN_READ_OLD = """        let scrim = rdil_ui::popup::scrim_color(self.scrim_color(), self.scrim_opacity(), self.dim());
        let on_press = self.close_on_press_outside() && (self.close_policy() & 15) != 0;
        let on_escape = self.close_on_escape() && (self.close_policy() & 16) != 0;
"""
OPEN_READ_NEW = """        let (scrim, opacity, dim) = (self.scrim_color(), self.scrim_opacity(), self.dim());
        let (on_press, on_escape, policy) = (self.close_on_press_outside(), self.close_on_escape(), self.close_policy());
"""
OPEN_SET_OLD = """        p.modal = modal;
        p.scrim = scrim;
        p.dismiss_on_press = on_press;
        p.close_on_escape = on_escape;
"""
OPEN_SET_NEW = """        rdil_ui::popup::policy(p, modal, scrim, opacity, dim, on_press, on_escape, policy);
"""


TAB_KEYS_TWICE = '    // Home and End: the first and the last tab that can be gone to, picked\n    // and given the keyboard, as the arrows pick the one beside (ButtonBase).\n    // The keys come up from the tab that has them (controls review\n    // 2026-12-25: a long bar was an arrow a tab).\n    Keys.onPressed: {\n        if (key == Dil.Key_Home || key == Dil.Key_End) && modifiers == Dil.NoModifier && control.count > 0 {\n            let by: int = key == Dil.Key_Home ? 1 : -1\n            var to: int = key == Dil.Key_Home ? 0 : control.count - 1\n            while to >= 0 && to < control.count && !control.dil_usable(to) { to = to + by }\n            if to >= 0 && to < control.count {\n                control.currentIndex = to\n                control.dil_focusTab(to)\n                accepted = true\n            }\n        }\n    }\n'
SPIN_WIDEST_TWICE = '\n    // Never shown: the two ends of the range, measured (dil_numberW).\n    Text {\n        id: widest\n        visible: false\n        text: control.textFromValue(control.from, "") + "\\n" + control.textFromValue(control.to, "")\n        font.pixelSize: control.font_pixelSize\n        font.family: control.font_family\n        font.weight: control.dil_shownWeight\n        font.italic: control.font_italic\n        font.capitalization: control.font_capitalization\n    }\n'


def by_hand():
    # The structural conflicts (the native includes DIL has and this has not, the imports
    # at the top, bodies that are Rust here): this side's.
    for rel, n in (("common/range_slider.dil", 1), ("common/dial.dil", 1), ("common/slider.dil", 1),
                   ("common/editable_tool_bar.dil", 2), ("common/text_area.dil", 2)):
        with Patch(rel) as p:
            p.conflicts(*(["ours"] * n))
    with Patch("common/segmented_button.dil") as p:
        p.conflicts("theirs")
    with Patch("neu/button_background.dil") as p:
        p.conflicts("theirs")

    for rel in ("common/spin_box.dil", "common/combo_box.dil", "common/swipe_view.dil"):
        with Patch(rel) as p:
            p.conflicts("ours")
            p.rep(WHEEL_CPP, WHEEL_RUST)
    with Patch("common/tumbler.dil") as p:
        p.rep(INPUT_INCLUDE, "")
        p.rep(WHEEL_CPP, WHEEL_RUST)
    with Patch("common/range_base.dil") as p:
        p.rep(WHEEL_DIL, WHEEL_RUST)

    with Patch("common/popup.dil") as p:
        p.conflicts("ours", "ours")
        p.rep(RESCRIM_OLD, RESCRIM_NEW)
        p.rep(OPEN_READ_OLD, OPEN_READ_NEW)
        p.rep(OPEN_SET_OLD, OPEN_SET_NEW)
    with Patch("common/dialog.dil") as p:
        p.conflicts("ours", "ours", "ours")
        p.rep(RESCRIM_OLD, RESCRIM_NEW)
        p.rep(OPEN_READ_OLD, OPEN_READ_NEW)
        p.rep(OPEN_SET_OLD, OPEN_SET_NEW)
    with Patch("common/menu.dil") as p:
        p.conflicts("ours", "ours", "ours", "ours")
        p.rep(RESCRIM_OLD, RESCRIM_NEW)
        p.rep(OPEN_READ_OLD, OPEN_READ_NEW)
        p.rep(OPEN_SET_OLD, OPEN_SET_NEW)

    with Patch("common/bottom_sheet.dil") as p:
        p.conflicts("ours", "theirs")
        p.rep("""    function dil_holdAsNeeded() native {
        const dil::Popup& p_ = dil::popup_for(&self);
        if (p_.opened() && p_.content == &self.root() && p_.modal == self.modal() &&
            p_.takes_keys == self.modal() && p_.close_on_escape == (self.modal() && self.dismissible()))
            return;
        self.fn_dil_hold(c);
    }
""", """    function dil_holdAsNeeded() native {
        let me = self.dil_root_item();
        let (modal, dismissible) = (self.modal(), self.dismissible());
        let p = rdil_ui::popup::popup_of(self.cx(), me);
        if p.opened() && p.content == Some(me) && p.modal == modal && p.takes_keys == modal && p.close_on_escape == (modal && dismissible) {
            return;
        }
        self.dil_hold_();
    }
""")

    with Patch("common/tab_bar.dil") as p:
        p.conflicts(
            "ours",
            """        let me = self.dil_root_item();
        let clear = rdil_ui::screen::inset_clear(self.cx(), me);
        self.set_dil_inset_clear_(clear);
    }
    onWidthChanged: { control.dil_askInset() }

    // The tabs share the bar equally while every label fits its share. Once
    // one would be cut, each tab is as wide as its own label asks (this at
    // least), and when together they are wider than the bar the row scrolls
    // sideways (a drag, or the current tab brought into view) -- as
    // Material's scrollable tabs are. The row used to scroll only once a
    // share fell under this width: six tabs on a phone were six ellipses
    // long before that (controls review 2026-12-25c). dil_spread() decides.
    // 0: never scrolls, the tabs only share and shrink.
""",
            "theirs",
            """    // Every tab the same width, as TabBar lays them out, while each label
    // fits its share; else each its own label's, and the row scrolls when
    // those are wider together than the bar (see minimumTabWidth).
    function dil_spread() native {
        let c = *self.c();
        let (me, row) = (self.dil_root_item(), self.row_item());
        let s = if c.scale > 0.0 { c.scale } else { 1.0 };
        let (sp, min) = (self.spacing() as f32 * s, self.minimum_tab_width() as f32 * s);
        let own_w = self.cx().tree.frame(me).w;
        let view = if own_w > 0.0 { (own_w / s - (self.safe_left() + self.safe_right()) as f32) * s } else { 0.0 };
        let shown = rdil_ui::nav::tab_bar_shown(&self.cx().tree, row);
        let (mut own, mut scrolls, mut want) = (false, false, 0.0f32);
        let mut count = 0;
        if min > 0.0 && shown > 0 && view > 0.0 {
            // With the equal share as each tab's least: the sum is the bar's
            // own width exactly when no label asks for more than its share.
            let share = ((view - (shown - 1) as f32 * sp) / shown as f32).max(0.0);
            let (total, n) = rdil_ui::nav::tab_bar_spread_own(&mut self.cx().tree, row, sp, share, view, &c);
            count = n;
            own = total > view + 0.5 * s;
            if own {
                let (w, n) = rdil_ui::nav::tab_bar_spread_own(&mut self.cx().tree, row, sp, min, view, &c);
                want = w;
                count = n;
                scrolls = want > view + 0.5 * s;
            }
        }
        if own {
            self.set_count(count);
            self.set_dil_want_w_(if scrolls { f64::from(want / s) } else { 0.0 });
        } else {
            let count = rdil_ui::nav::tab_bar_spread(&mut self.cx().tree, row);
            self.set_count(count);
            self.set_dil_want_w_(0.0);
        }
        self.set_dil_scrolls_(scrolls);
        // Each tab's width was just written directly; nothing declared here
""")
        p.rep(WHEEL_CPP, WHEEL_RUST)
        # The earlier review's dil_focusTab is here already, in Rust and a few lines up
        # (carry_1225b.py): the merge took DIL's for a new one and put it in again.
        p.rep("""    function dil_focusTab(i: int) native {
        dil::Item* t_ = dil::tab_bar_item(row, i);
        if (t_ && t_->visible)
            t_->force_active_focus();
    }
""", "")

    with Patch("common/date_picker.dil") as p:
        found = CONFLICT.findall(p.text)
        if len(found) != 3:
            raise SystemExit("date_picker.dil: %d conflicts (wanted 3)" % len(found))
        old_sig = "    function dil_parse(text: string, pattern: string, am: string, pm: string) -> date reads() native {\n"
        assert found[0][0].startswith(old_sig)
        first = ("""    // What is typed between the numbers may be any of . / - or a space,
    // whichever the pattern has: "22-11-1999" was no date where the language
    // writes 22/11/1999. A year of one or two digits is the nearest one that
    // ends so, no more than twenty years on from `thisYear`: 85 is 1985, not
    // 2085 (controls review 2026-12-25c).
    function dil_parse(text: string, pattern: string, am: string, pm: string, thisYear: int) -> date reads() native {
""" + found[0][0][len(old_sig):])
        second = """                let sep = c == b'.' || c == b'/' || c == b'-';
                for _ in 0..run {
                    if c == b' ' {
                        while i < t.len() && t[i] == b' ' {
                            i += 1;
                        }
                        continue;
                    }
                    if i >= t.len() {
                        return Date::invalid();
                    }
                    let g = t[i];
                    if g != c && !(sep && (g == b'.' || g == b'/' || g == b'-' || g == b' ')) {
                        return Date::invalid();
                    }
                    i += 1;
                    if sep {
                        while i < t.len() && t[i] == b' ' {
                            i += 1;
                        }
                    }
"""
        year_old = """            // One or two digits of a year are this century's, whatever the
            // format writes: 25 typed for a yyyy was the year 25.
            if slot == 0 && n <= 2 {
                v += 2000;
            }
"""
        assert found[2][0].count(year_old) == 1
        third = found[2][0].replace(year_old, """            // One or two digits of a year are the nearest year that ends
            // so, whatever the format writes (25 typed for a yyyy was the
            // year 25): this century's, or the last one's when that would be
            // more than twenty years on.
            if slot == 0 && n <= 2 {
                v += (thisYear / 100) * 100;
                if v > thisYear + 20 {
                    v -= 100;
                }
            }
""")
        p.conflicts(first, second, third)
        p.rep(INPUT_INCLUDE, "")
        p.rep(WHEEL_CPP, WHEEL_RUST)

    with Patch("common/autocomplete_field.dil") as p:
        start = p.text.index("    function dil_fold(s: string) -> string reads() native {")
        end = p.text.index("        return out_;\n    }\n", start) + len("        return out_;\n    }\n")
        p.text = p.text[:start] + """    function dil_fold(s: string) -> string reads() native {
        const K1: &[u8] = b"aaaaaa?ceeeeiiiidnooooo?ouuuuy?saaaaaa?ceeeeiiiidnooooo?ouuuuy?y";
        const K2: &[u8] = b"aaaaaaccccccccddddeeeeeeeeeegggggggghhhhiiiiiiiiii??jjkk?llllllllllnnnnnnnnnoooooo??rrrrrrssssssssttttttuuuuuuuuuuuuwwyyyzzzzzzs";
        let mut out = String::with_capacity(s.len());
        for ch in s.chars() {
            let cp = ch as u32;
            let to = if (0xC0..=0xFF).contains(&cp) {
                K1[(cp - 0xC0) as usize]
            } else if (0x100..=0x17F).contains(&cp) {
                K2[(cp - 0x100) as usize]
            } else {
                b'?'
            };
            out.push(if to != b'?' { to as char } else { ch });
        }
        return out;
    }
""" + p.text[end:]

    # Two pieces of the earlier review, here already a few lines from where DIL has them
    # (put there by hand, carry_1225b.py), were taken for new and put in again: the second
    # of each goes.
    for rel, block in (("common/tab_bar.dil", TAB_KEYS_TWICE), ("common/spin_box.dil", SPIN_WIDEST_TWICE)):
        with Patch(rel) as p:
            if p.text.count(block) == 2:
                at = p.text.rindex(block)
                p.text = p.text[:at] + p.text[at + len(block):]

    # Every other file merged clean: checked for what must not be here.
    for rel in FILES + NEW:
        with Patch(rel + ".dil"):
            pass


if __name__ == "__main__":
    if "--hand-only" not in sys.argv:
        merge()
    if "--merge-only" in sys.argv:
        sys.exit(0)
    by_hand()
    print("carried %d files, %d new" % (len(FILES), len(NEW)))
