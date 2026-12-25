#!/usr/bin/env python3
"""The by-hand part of carrying DIL's controls review of 2026-12-24 over (after carry.py):
the six conflicts, and the new native bodies written in Rust. Run once, from the repo root."""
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
            out = self.text.replace("\n", "\r\n") if self.crlf else self.text
            io.open(self.path, "w", encoding="utf-8", newline="").write(out)
        return False


PLAIN = "    function dil_plain(t: string) -> string reads() native { return rdil_ui::mnemonic::shown(&t); }"

with Patch("common/button_base.dil") as p:
    p.keep_ours()   # (no native { } of includes here)
    start = p.text.index("    function dil_arrowTo(forward: bool) -> bool native {")
    end = p.text.index("    // The label as it is shown and said")
    p.text = p.text[:start] + """    function dil_arrowTo(forward: bool) -> bool native {
        let c = *self.c();
        let me = self.dil_root_item();
        let Some(parent) = self.cx().tree.get(me).and_then(|n| n.parent) else { return false };
        let mut at = me;
        let mut found = None;
        for _ in 0..256 {
            let Some(next) = self.cx().tree.next_in_chain(parent, Some(at), forward) else { break };
            if next == me {
                break;
            }
            if rdil_ui::checkgroup::check_peer(self.cx(), me, next) {
                found = Some(next);
                break;
            }
            at = next;
        }
        let Some(to) = found else { return false };
        self.cx().tree.force_active_focus(to);
        self.with_dispatch(|cx, d| rdil_ui::focus::offer_key(cx, d, &c, to, to, rdil_ui::keys::Key_Space));
        return true;
    }
""" + p.text[end:]
    p.rep("    function dil_plain(t: string) -> string reads() native { return dil::mnemonic::shown(t); }", PLAIN)

with Patch("common/menu_item.dil") as p:
    p.keep_ours()
    p.rep("    function dil_plain(t: string) -> string reads() native { return dil::mnemonic::shown(t); }", PLAIN)

with Patch("common/swipe_delegate.dil") as p:
    p.keep_ours()
    p.rep("    function dil_plain(t: string) -> string reads() native { return dil::mnemonic::shown(t); }", PLAIN)

with Patch("common/popup.dil") as p:
    p.keep_ours()
    p.rep("""        if (self.modal() && !dil::focus::active(self.root()))
            self.root().force_active_focus();
""", """        if modal && self.cx().tree.active_focus_item(me).is_none() {
            self.cx().tree.force_active_focus(me);
        }
""")

with Patch("common/page_indicator.dil") as p:
    p.keep_ours()
    p.rep("""        if x < 0.0 || y < 0.0 || x as f32 * c.scale > frame.w || y as f32 * c.scale > frame.h {""",
          """        let reach = self.dil_reach_() as f32 * c.scale;
        if x < 0.0 || (y as f32) * c.scale < -reach || x as f32 * c.scale > frame.w || y as f32 * c.scale > frame.h + reach {""")

with Patch("common/autocomplete_field.dil") as p:
    p.keep_ours()
    p.rep("""        let max_height = self.max_popup_height() as f32;
        let dismissed = self.fire_dil_dismissed_();
        let p = rdil_ui::popup::popup_of(self.cx(), me);
        p.content = Some(list);
""", """        let max_height = self.max_popup_height() as f32;
        let (enter, exit, grow) = (self.enter_duration() as f32, self.exit_duration() as f32, self.enter_scale() as f32);
        let dismissed = self.fire_dil_dismissed_();
        let p = rdil_ui::popup::popup_of(self.cx(), me);
        p.content = Some(list);
        p.enter_ms = enter;
        p.exit_ms = exit;
        p.enter_scale = grow;
""")
    # The flag "shut by Escape" is dil_escaped here: dil_dismissed is this file's
    # on-dismiss function.
    p.text = p.text.replace("control.dil_dismissed", "control.dil_escaped")
    p.rep("    property bool dil_dismissed: false", "    property bool dil_escaped: false")

with Patch("common/tab_bar.dil") as p:
    p.rep("""        const dil::Item* t_ = dil::tab_bar_item(row, i);
        return t_ && t_->visible && t_->enabled;
""", """        let row = self.row_item();
        let t = &self.cx().tree;
        return rdil_ui::nav::tab_bar_item(t, row, i).is_some_and(|k| t.get(k).is_some_and(|n| n.visible && n.enabled));
""")

with Patch("common/date_picker.dil") as p:
    start = p.text.index("    function dil_patternOf(sample: string) -> string reads() native {")
    end = p.text.index("    property real   cellSize:")
    p.text = p.text[:start] + """    function dil_patternOf(sample: string) -> string reads() native {
        let s = sample.as_bytes();
        let mut out = String::new();
        let (mut d, mut m, mut y) = (false, false, false);
        let mut i = 0usize;
        while i < s.len() {
            let ch = s[i];
            if ch.is_ascii_digit() {
                let mut j = i;
                while j < s.len() && s[j].is_ascii_digit() {
                    j += 1;
                }
                let n = &sample[i..j];
                if n == "22" && !d {
                    out.push_str("dd");
                    d = true;
                } else if n == "11" && !m {
                    out.push_str("MM");
                    m = true;
                } else if (n == "1999" || n == "99") && !y {
                    out.push_str("yyyy");
                    y = true;
                } else {
                    return "yyyy-MM-dd".to_string();
                }
                i = j;
            } else if matches!(ch, b'.' | b'/' | b'-' | b' ') {
                out.push(ch as char);
                i += 1;
            } else {
                // a month's name, another script's digits
                return "yyyy-MM-dd".to_string();
            }
        }
        while out.ends_with(['.', '/', '-', ' ']) {
            out.pop();
        }
        return if d && m && y { out } else { "yyyy-MM-dd".to_string() };
    }
""" + p.text[end:]
print("ok")
