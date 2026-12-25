#!/usr/bin/env python3
"""The by-hand part of carrying DIL's second controls review of 2026-12-25 over (after
carry.py): the conflicts, the new native bodies written in Rust, and the two new files
(range_base.dil, value_base.dil). Run once, from the repo root."""
import io
import os
import re

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
DIL = os.path.normpath(os.path.join(ROOT, "..", "dil", "dil", "controls"))

CONFLICT = re.compile(r"<<<<<<< rdil\n(.*?)=======\n(.*?)>>>>>>> dil-now\n", re.S)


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


ASK_CPP = """    function dil_askInset() native {
        self.set_dil_insetClear(dil::screen::inset_clear(&self.root()));
    }"""
ASK_RUST = """    function dil_askInset() native {
        let me = self.dil_root_item();
        let clear = rdil_ui::screen::inset_clear(self.cx(), me);
        self.set_dil_inset_clear_(clear);
    }"""
SCREEN_INCLUDE = """native {
#include "dil/runtime/dil_screen.h"
}

"""
RESCRIM = """        }
        let (me, modal) = (self.dil_root_item(), self.modal());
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
        self.cx().tree.want_next_frame();
"""

# ---- the bars and the safe area ---------------------------------------------
with Patch("common/application_window.dil") as p:
    p.rep("""    function dil_markBody() native { dil::screen::inset_clear_mark(&body); }
    Component.onDestruction: native { dil::screen::inset_clear_drop(&body); }""",
          """    function dil_markBody() native {
        let body = self.body_item();
        rdil_ui::screen::inset_clear_mark(self.cx(), body);
    }
    Component.onDestruction: native {
        let body = self.body_item();
        rdil_ui::screen::inset_clear_drop(self.cx(), body);
    }""")

for f in ("common/tool_bar.dil", "common/navigation_bar.dil"):
    with Patch(f) as p:
        p.rep(SCREEN_INCLUDE, "")
        p.rep(ASK_CPP, ASK_RUST)

for f in ("common/editable_tool_bar.dil", "common/large_top_app_bar.dil", "common/toast_manager.dil"):
    with Patch(f) as p:
        p.conflicts("ours")
        p.rep(ASK_CPP, ASK_RUST)

# ---- TabBar: tabs as wide as their labels in a row that scrolls, Home and End -
with Patch("common/tab_bar.dil") as p:
    p.conflicts("ours", """        let c = *self.c();
        let (me, row) = (self.dil_root_item(), self.row_item());
        let s = if c.scale > 0.0 { c.scale } else { 1.0 };
        let (sp, min) = (self.spacing() as f32 * s, self.minimum_tab_width() as f32 * s);
        let own_w = self.cx().tree.frame(me).w;
        let view = if own_w > 0.0 { (own_w / s - (self.safe_left() + self.safe_right()) as f32) * s } else { 0.0 };
        let shown = rdil_ui::nav::tab_bar_shown(&self.cx().tree, row);
        if min > 0.0 && shown > 0 && view > 0.0 && shown as f32 * min + (shown - 1) as f32 * sp > view + 0.5 * s {
            let (want, count) = rdil_ui::nav::tab_bar_spread_own(&mut self.cx().tree, row, sp, min, view, &c);
            self.set_count(count);
            self.set_dil_want_w_(f64::from(want / s));
        } else {
            let count = rdil_ui::nav::tab_bar_spread(&mut self.cx().tree, row);
            self.set_count(count);
            self.set_dil_want_w_(0.0);
        }
        // Each tab's width was just written directly; nothing declared here
""")
    p.rep(ASK_CPP, ASK_RUST)
    p.rep("""    function dil_focusTab(i: int) native {
        dil::Item* t_ = dil::tab_bar_item(row, i);
        if (t_ && t_->visible)
            t_->force_active_focus();
    }""", """    function dil_focusTab(i: int) native {
        let row = self.row_item();
        let t = &mut self.cx().tree;
        let tab = rdil_ui::nav::tab_bar_item(t, row, i);
        if let Some(tab) = tab.filter(|&k| t.get(k).is_some_and(|n| n.visible)) {
            t.force_active_focus(tab);
        }
    }""")

# ---- the popups: the close policy follows live --------------------------------
with Patch("common/popup.dil") as p:
    def ours_tail(text):
        return text
    m = CONFLICT.search(p.text)
    # Ours runs on past the function's end (dil_dismissed follows it): the scrim's
    # lines are the first eight, and the rest is kept as it is.
    ours = m.group(1)
    old = """        }
        let (me, modal) = (self.dil_root_item(), self.modal());
        let scrim = rdil_ui::popup::scrim_color(self.scrim_color(), self.scrim_opacity(), self.dim());
        let p = rdil_ui::popup::popup_of(self.cx(), me);
        p.modal = modal;
        p.scrim = scrim;
        self.cx().tree.want_next_frame();
"""
    assert ours.startswith(old), "popup.dil: the scrim's lines moved"
    p.conflicts(RESCRIM + ours[len(old):])

with Patch("common/dialog.dil") as p:
    m = CONFLICT.search(p.text)
    ours = m.group(1)
    old = """        }
        let (me, modal) = (self.dil_root_item(), self.modal());
        let scrim = rdil_ui::popup::scrim_color(self.scrim_color(), self.scrim_opacity(), self.dim());
        let p = rdil_ui::popup::popup_of(self.cx(), me);
        p.modal = modal;
        p.scrim = scrim;
        self.cx().tree.want_next_frame();
"""
    assert ours.startswith(old), "dialog.dil: the scrim's lines moved"
    p.conflicts(RESCRIM + ours[len(old):], """            if desktop && kind != 0 {
                self.set_dil_default_on_(true);
                let tick = self.dil_default_tick_() + 1;
                self.set_dil_default_tick_(tick);
""")

with Patch("common/menu.dil") as p:
    p.conflicts("ours", RESCRIM, """        if x <= -999999.0 && y <= -999999.0 {
            let c = *self.c();
            let at = rdil_ui::input::mouse_at(self.cx()).filter(|_| rdil_ui::screen::platform::is_desktop(self.cx()));
            if let Some(at) = at {
                let k = if c.scale > 0.0 { c.scale } else { 1.0 };
                self.dil_popup_screen_(f64::from((at.x - c.bounds.x) / k), f64::from((at.y - c.bounds.y) / k));
                return;
            }
            self.open();
""")

with Patch("common/color_picker_palette.dil") as p:
    p.conflicts("""        let (me, menu) = (self.dil_root_item(), self.menu_item());
        let (enter, exit, grow) = (self.enter_duration() as f32, self.exit_duration() as f32, self.enter_scale() as f32);
        let dismissed = self.fire_dil_dismissed_();
        let p = rdil_ui::popup::popup_of(self.cx(), me);
        p.content = Some(menu);
        p.enter_ms = enter;
        p.exit_ms = exit;
        p.enter_scale = grow;
        p.anchor = Some(me);
        p.gap = 4.0;
        p.hug = true;
""")

# ---- the list a sheet and a pull follow ---------------------------------------
with Patch("common/bottom_sheet.dil") as p:
    p.conflicts("""        let (me, holder, gone) = (self.dil_root_item(), self.content_holder_item(), self.fire_dil_list_gone_());
        let panel = self.panel_item();
        let c = *self.c();
        let s = c.scale;
        // The view the screen named, else the first list there is in the
        // content (Tree::flick_first_list_in says what counts as one).
        let named = self.scroll_target().filter(|&w| self.cx().tree.flickable(w).is_some());
        let now = named.or_else(|| self.cx().tree.flick_first_list_in(holder));
        // How far down the sheet the list begins: what is above it there (a
        // title, a row of buttons) drags the sheet (headDrag).
        {
            let k = if s > 0.0 { s } else { 1.0 };
            let t = &self.cx().tree;
            let top = now.map(|l| (t.frame(l), t.frame(panel))).filter(|(l, _)| l.h > 0.0).map_or(0.0, |(l, p)| f64::from((l.y - p.y) / k));
            self.set_dil_list_top_(top);
        }
        let was = self.dil_list_().filter(|&w| self.cx().tree.flickable(w).is_some());
        if was == now {
            return;
        }
        let t = &mut self.cx().tree;
        if let Some(old) = was {
            t.flick_forget_gone(old, me);
            if let Some(f) = t.flickable_mut(old) {
                f.nested_pull_top -= 1;
            }
        }
        let mut last = None;
        if let Some(new) = now {
            t.flick_on_gone(new, me, gone);
            if let Some(f) = t.flickable_mut(new) {
                f.nested_pull_top += 1;
                last = Some(f64::from(f.content_y() / s));
            }
""")

with Patch("common/pull_to_refresh.dil") as p:
    p.conflicts("""        let (me, holder, gone) = (self.dil_root_item(), self.holder_item(), self.fire_dil_target_gone_());
        // The view the screen named, else the first list there is inside
        // (Tree::flick_first_list_in says what counts as one).
        let named = self.scroll_target().filter(|&w| self.cx().tree.flickable(w).is_some());
        let now = named.or_else(|| self.cx().tree.flick_first_list_in(holder));
        let was = self.dil_target_().filter(|&w| self.cx().tree.flickable(w).is_some());
        if was == now {
            return;
        }
        let t = &mut self.cx().tree;
        if let Some(old) = was {
            t.flick_forget_gone(old, me);
            if let Some(f) = t.flickable_mut(old) {
                f.pull_refresh = false;
            }
        }
        let mut seen = None;
        if let Some(new) = now {
            t.flick_on_gone(new, me, gone);
            seen = t.flickable(new).map(|f| f.refresh_count());
        }
        self.set_dil_target_(now);
        self.set_dil_has_target_(now.is_some());
        if let Some(n) = seen {
            self.set_dil_seen_(n);
        }
        self.dil_apply_();
""")

# ---- TextArea: lines that do not wrap -----------------------------------------
with Patch("common/text_area.dil") as p:
    p.rep("""    function dil_wrapDir() native {
        const bool wide_ = self.wrapMode() == "NoWrap";
        self.n_flick_.flickable_direction = wide_ ? dil::Flickable::Direction::HorizontalAndVertical
                                                  : dil::Flickable::Direction::Vertical;
        self.n_flick_.reveal_h = wide_;
        if (!wide_)
            self.n_flick_.set_content_x(0.0f);
        dil::relayout(&self.n_flick_);
    }""", """    function dil_wrapDir() native {
        let (flick, wide) = (self.flick_item(), self.wrap_mode() == "NoWrap");
        let t = &mut self.cx().tree;
        if let Some(f) = t.flickable_mut(flick) {
            f.flickable_direction = if wide { rdil_ui::flick::Direction::HorizontalAndVertical } else { rdil_ui::flick::Direction::Vertical };
            f.reveal_h = wide;
        }
        if !wide {
            t.set_content_x(flick, 0.0);
        }
        t.relayout(flick);
    }""")
    p.conflicts("ours")
    p.rep("""    Component.onCompleted: native {
        let (me, edit, flick, bar) = (self.dil_root_item(), self.edit_item(), self.flick_item(), self.bar_item());""",
          """    Component.onCompleted: native {
        self.dil_wrap_dir_();
        let (me, edit, flick, bar) = (self.dil_root_item(), self.edit_item(), self.flick_item(), self.bar_item());""")

# ---- the range's shared base --------------------------------------------------
for f, base in (("common/slider.dil", "value_base.dil"), ("common/dial.dil", "value_base.dil"),
                ("common/range_slider.dil", "range_base.dil")):
    with Patch(f) as p:
        p.conflicts('import "%s"\n' % base, "theirs")

RUST_SLOP = """    function dil_slop() -> real native {
        let c = self.c();
        return f64::from(rdil_ui::input::drag_threshold(c) / (if c.scale > 0.0 { c.scale } else { 1.0 }));
    }"""
CPP_SLOP = """    function dil_slop() -> real native {
        return dil::drag_threshold(c) / (c.scale > 0.0f ? c.scale : 1.0f);
    }"""
for name in ("range_base.dil", "value_base.dil"):
    src = io.open(os.path.join(DIL, "common", name), encoding="utf-8", newline="").read().replace("\r\n", "\n")
    if name == "range_base.dil":
        assert src.count(CPP_SLOP) == 1
        src = src.replace(CPP_SLOP, RUST_SLOP)
        inc = 'native {\n#include "dil/runtime/dil_input.h"\n}\n\n'
        assert src.count(inc) == 1
        src = src.replace(inc, "")
    assert "dil::" not in re.sub(r"//[^\n]*", "", src) and "#include" not in src, name
    io.open(os.path.join(ROOT, "controls", "common", name), "w", encoding="utf-8", newline="").write(src)

print("carried")
