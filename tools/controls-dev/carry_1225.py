#!/usr/bin/env python3
"""The by-hand part of carrying DIL's controls review of 2026-12-25 over (after carry.py):
the three conflicts, and the new native bodies written in Rust. Run once, from the repo root."""
import io
import os
import re

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))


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

    def keep_ours(self):
        """Every conflict resolved to this side's text."""
        self.text = re.sub(r"<<<<<<< rdil\n(.*?)=======\n.*?>>>>>>> dil-now\n", r"\1", self.text, flags=re.S)

    def __exit__(self, kind, value, trace):
        if kind is None:
            assert "<<<<<<<" not in self.text and ">>>>>>>" not in self.text, self.path
            assert "dil::" not in re.sub(r"//[^\n]*", "", self.text), self.path
            out = self.text.replace("\n", "\r\n") if self.crlf else self.text
            io.open(self.path, "w", encoding="utf-8", newline="").write(out)
        return False


CPP_SLOP = """    function dil_slop() -> real native {
        return dil::drag_threshold(c) / (c.scale > 0.0f ? c.scale : 1.0f);
    }"""
RUST_SLOP = """    function dil_slop() -> real native {
        let c = self.c();
        return f64::from(rdil_ui::input::drag_threshold(c) / (if c.scale > 0.0 { c.scale } else { 1.0 }));
    }"""
CPP_INPUT = """native {
#include "dil/runtime/dil_input.h"
}

"""

with Patch("common/picker_slider.dil") as p:
    p.keep_ours()
    p.rep(CPP_SLOP, RUST_SLOP)

with Patch("common/saturation_lightness_picker.dil") as p:
    p.rep(CPP_INPUT, "")
    p.rep(CPP_SLOP, RUST_SLOP)

with Patch("common/time_picker.dil") as p:
    p.rep(CPP_INPUT, "")
    p.rep(CPP_SLOP, RUST_SLOP)

with Patch("common/editable_tool_bar.dil") as p:
    # The include block and dil_setDragged are this side's; dil_slop is new.
    p.rep("""<<<<<<< rdil
=======
    function dil_setDragged(at: int) native { dil::toolbar_for(&self).set_dragged(at); }
    // The runtime's own touch slop, in dp.
""" + CPP_SLOP + """
>>>>>>> dil-now
""", """    // The runtime's own touch slop, in dp.
""" + RUST_SLOP + "\n")
    p.keep_ours()

with Patch("common/bottom_sheet.dil") as p:
    p.keep_ours()
    p.rep("""    function dil_keys(on: bool) native {
        dil::Item& r_ = self.root();
        if (on && !dil::focus::active(r_))
            r_.force_active_focus();
        else if (!on)
        {
            dil::Item* a_ = dil::focus::active(r_);
            if (a_ && a_ != &r_)
            {
                a_->set_focus(false);
                a_->blur();
            }
            if (dil::focus::active(r_) == &r_)
                r_.set_focus(false);
        }
    }""", """    function dil_keys(on: bool) native {
        let me = self.dil_root_item();
        let active = self.cx().tree.active_focus_item(me);
        if on && active.is_none() {
            self.cx().tree.force_active_focus(me);
        } else if !on {
            if let Some(a) = active.filter(|&a| a != me) {
                self.cx().tree.set_focus(a, false);
                self.with_dispatch(|cx, d| rdil_ui::textinput::blur(cx, d, a));
            }
            if self.cx().tree.active_focus_item(me) == Some(me) {
                self.cx().tree.set_focus(me, false);
            }
        }
    }""")

with Patch("common/drawer.dil") as p:
    p.rep("""    function dil_holdAsNeeded() native {
        const dil::Popup& p_ = dil::popup_for(&self);
        const bool out_ = self.position() > 0.0;
        if (p_.opened() && p_.content == &self.root() && p_.modal == (self.modal() && out_) &&
            p_.takes_keys == out_ && p_.close_on_escape == (out_ && self.interactive()))
            return;
        self.fn_dil_hold(c);
    }""", """    function dil_holdAsNeeded() native {
        let me = self.dil_root_item();
        let out = self.position() > 0.0;
        let (modal, interactive) = (self.modal(), self.interactive());
        let p = rdil_ui::popup::popup_of(self.cx(), me);
        if p.opened() && p.content == Some(me) && p.modal == (modal && out) && p.takes_keys == out
            && p.close_on_escape == (out && interactive)
        {
            return;
        }
        self.dil_hold_();
    }""")

print("carried")
