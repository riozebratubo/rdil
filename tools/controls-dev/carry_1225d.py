#!/usr/bin/env python3
"""The by-hand part of carrying DIL's fourth controls review of 2026-12-25 over. Run once,
from the repo root, after `python tools/controls-dev/carry.py` (which left four files with
conflict markers: their native bodies are Rust here and C++ there):

    python tools/controls-dev/carry.py
    python tools/controls-dev/carry_1225d.py
    python tools/controls-dev/dup_scan.py

Each conflict takes this side, and what DIL changed inside those bodies is written in Rust:
an AutocompleteField's list closes on Escape itself and says so; a ComboBox with no rows
opens nothing; a typed date may end in a separator; a Dialog counts the Back and Escape it
does not close on (rdil_ui::popup::Popup::on_back).
"""
import io
import os
import re

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
CONFLICT = re.compile(r"<<<<<<< rdil\n(.*?)=======\n(.*?)>>>>>>> dil-now\n", re.S)


def edit(rel, pairs):
    path = os.path.join(ROOT, "controls", rel.replace("/", os.sep))
    raw = io.open(path, encoding="utf-8", newline="").read()
    crlf = "\r\n" in raw
    s = raw.replace("\r\n", "\n")
    s = CONFLICT.sub(lambda m: m.group(1), s)
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit("%s: expected once, found %d times: %r" % (rel, s.count(old), old[:60]))
        s = s.replace(old, new)
    io.open(path, "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)


def main():
    edit("common/autocomplete_field.dil", [
        ("""    function dil_dismissed() {
        opened = false
        highlightedIndex = -1
    }
""", """    function dil_dismissed() {
        opened = false
        highlightedIndex = -1
        dil_escaped = true
    }
"""),
        ("""        p.close_on_escape = false; // Escape is the field's, above
""", """        // Escape and Back shut the list, and nothing under it: left to the
        // field's own keys, they went first to whatever else was open -- a
        // dialog the field is in closed, a pushed page was popped -- with the
        // list still up (controls review 2026-12-25d).
        p.close_on_escape = true;
"""),
    ])
    edit("common/combo_box.dil", [
        ("""        if self.opened() {
            return;
        }
        let (me, list) = (self.dil_root_item(), self.list_item());
        let (enter, exit, grow) = (self.enter_duration() as f32, self.exit_duration() as f32, self.enter_scale() as f32);
        let over_box""", """        if self.opened() {
            return;
        }
        // No rows: nothing to show. It opened an empty card, the height of
        // its padding (controls review 2026-12-25d).
        if self.count() <= 0 {
            return;
        }
        let (me, list) = (self.dil_root_item(), self.list_item());
        let (enter, exit, grow) = (self.enter_duration() as f32, self.exit_duration() as f32, self.enter_scale() as f32);
        let over_box"""),
    ])
    edit("common/date_picker.dil", [
        ("""        while i < t.len() && t[i] == b' ' {
            i += 1;
        }
        if i != t.len() || f[0] < 0 {
            return Date::invalid();
        }
""", """        // What a language writes after the last number ("1999. 11. 22.") and
        // spaces: no part of the date, and no reason to refuse it.
        while i < t.len() && matches!(t[i], b' ' | b'.' | b'/' | b'-') {
            i += 1;
        }
        if i != t.len() || f[0] < 0 {
            return Date::invalid();
        }
"""),
    ])
    edit("common/dialog.dil", [
        ("""    function present() native {
        let (me, at, footer)""", """    // Back or Escape while it does not close on them (Popup::on_back): counted,
    // for whoever holds the dialog (dil_backs).
    function dil_backed() {
        dil_backs = dil_backs + 1
    }

    function present() native {
        let (me, at, footer)"""),
        ("""        let dismissed = self.fire_dil_dismissed_();
        let desktop""", """        let dismissed = self.fire_dil_dismissed_();
        let backed = self.fire_dil_backed_();
        let desktop"""),
        ("""        // A press outside, or Back: dil_dismissed.
        p.on_dismiss = Some(dismissed);
""", """        // A press outside, or Back: dil_dismissed.
        p.on_dismiss = Some(dismissed);
        p.on_back = Some(backed);
"""),
    ])
    print("carried: autocomplete_field, combo_box, date_picker, dialog")


if __name__ == "__main__":
    main()
