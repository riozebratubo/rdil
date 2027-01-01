#!/usr/bin/env python3
"""The by-hand part of carrying DIL's sixth controls audit (2027-01-01f) after carry.py:
the seven files it left with conflict markers, and the C++ natives that merged clean.

Every conflict is between a native body that is Rust here and C++ there, so each takes
rdil's side, and what DIL's side added is then written in Rust:

  - dil_isUp(): whether the control's popup is up (`opened`, written, opens and closes);
  - open() and close() ask the popup, not the property, whether it is up;
  - a modal Dialog or Popup opening in the middle of a press cancels the press;
  - activated(index) from a TabBar's and a navigation bar's registry callback.

    python tools/controls-dev/carry_0101c.py
"""
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
C = os.path.normpath(os.path.join(HERE, "..", "..", "controls", "common"))

MARK = re.compile(r"<<<<<<< rdil\n(.*?)=======\n.*?>>>>>>> dil-now\n", re.S)
UP = "rdil_ui::popup::popup_open_of(self.cx(), me)"


CRLF = set()


def read(name):
    s = open(os.path.join(C, name), encoding="utf-8", newline="").read()
    if "\r\n" in s:      # each file keeps the line endings it had
        CRLF.add(name)
        s = s.replace("\r\n", "\n")
    return s


def write(name, s):
    if name in CRLF:
        s = s.replace("\n", "\r\n")
    open(os.path.join(C, name), "w", encoding="utf-8", newline="").write(s)


def once(s, old, new, name, count=1):
    assert s.count(old) == count, (name, s.count(old), old[:60])
    return s.replace(old, new)


IS_UP_CPP = "    function dil_isUp() -> bool native { return dil::popup_for(&self).opened(); }\n"
IS_UP_RS = ("    function dil_isUp() -> bool native {\n"
            "        let me = self.dil_root_item();\n"
            "        return " + UP + ";\n"
            "    }\n")

CANCEL = ("        // A modal one opening in the middle of a press -- a timer's, a reply's\n"
          "        // -- ends the press: the button under the scrim stayed down and its\n"
          "        // release still clicked, a slider went on following the finger\n"
          "        // (controls audit 2027-01-01f). Queued, as a host's own cancel is.\n"
          "        if modal && !rdil_ui::popup::popup_open_of(self.cx(), me) {\n"
          "            self.cx().tree.cancel_input(0.0);\n"
          "        }\n")

SET_CURRENT_OLD = "    function dil_setCurrent(index: int) { currentIndex = index }\n"
SET_CURRENT_NEW = ("    // (a tab tapped, or picked with the arrows: the user's, so `activated`)\n"
                   "    function dil_setCurrent(index: int) {\n"
                   "        let moved: bool = currentIndex != index\n"
                   "        currentIndex = index\n"
                   "        if moved { activated(index) }\n"
                   "    }\n")

for name in ("autocomplete_field.dil", "combo_box.dil", "dialog.dil", "menu.dil", "navigation_bar_base.dil",
             "popup.dil", "tab_bar.dil", "color_picker_palette.dil", "tool_tip.dil"):
    s = read(name)
    s, n = MARK.subn(lambda m: m.group(1), s)
    if IS_UP_CPP in s:
        s = once(s, IS_UP_CPP, IS_UP_RS, name)

    if name == "combo_box.dil":
        s = once(s, "        if self.opened() {\n            return;\n        }\n        // No rows",
                 "        let me = self.dil_root_item();\n        if " + UP + " {\n            return;\n        }\n        // No rows", name)
    elif name == "autocomplete_field.dil":
        s = once(s, "        if self.opened() {\n            return;\n        }\n        let (me, list) = (self.dil_root_item(), self.list_item());\n",
                 "        let (me, list) = (self.dil_root_item(), self.list_item());\n        if " + UP + " {\n            return;\n        }\n", name)
        s = once(s, "        if !self.opened() {\n            return;\n        }\n        let me = self.dil_root_item();\n",
                 "        let me = self.dil_root_item();\n        if !" + UP + " && !self.opened() {\n            return;\n        }\n", name)
    elif name == "menu.dil":
        s = once(s, "        let (was, current) = (self.opened(), self.current_index());\n",
                 "        let me = self.dil_root_item();\n        let (was, current) = (" + UP + ", self.current_index());\n", name)
        s = once(s, "        let was = self.opened();\n        if !was {\n            self.emit_about_to_show();\n        }\n        self.dil_configure_();\n        let (overlap, top)",
                 "        let was = " + UP + ";\n        if !was {\n            self.emit_about_to_show();\n        }\n        self.dil_configure_();\n        let (overlap, top)", name)
        s = once(s, "        if self.opened() {\n            self.emit_about_to_hide();\n        }\n        let me = self.dil_root_item();\n",
                 "        let me = self.dil_root_item();\n        if " + UP + " {\n            self.emit_about_to_hide();\n        }\n", name)
    elif name == "popup.dil":
        s = once(s, "        p.on_dismiss = Some(dismissed);\n        let id = rdil_ui::popup::popup_for(self.cx(), me);\n        rdil_ui::popup::open(self.cx(), id);\n",
                 "        p.on_dismiss = Some(dismissed);\n" + CANCEL
                 + "        let id = rdil_ui::popup::popup_for(self.cx(), me);\n        rdil_ui::popup::open(self.cx(), id);\n", name)
    elif name == "dialog.dil":
        s = once(s, "        p.on_back = Some(backed);\n        let id = rdil_ui::popup::popup_for(self.cx(), me);\n        rdil_ui::popup::open(self.cx(), id);\n",
                 "        p.on_back = Some(backed);\n" + CANCEL
                 + "        let id = rdil_ui::popup::popup_for(self.cx(), me);\n        rdil_ui::popup::open(self.cx(), id);\n", name)
    elif name in ("navigation_bar_base.dil", "tab_bar.dil"):
        s = once(s, SET_CURRENT_OLD, SET_CURRENT_NEW, name)
    assert "<<<<<<<" not in s and ">>>>>>>" not in s, name
    write(name, s)
    print("%-28s %d conflicts taken as rdil's" % (name, n))
