#!/usr/bin/env python3
"""The by-hand part of carrying DIL's controls review of 2026-12-25e (after carry.py).

carry.py merged what merges; this settles the rest:

  - its conflicts: every one is DIL taking a native function out (the touch
    slop, the wheel's gathering, the insets' question) or adding C++ beside
    Rust -- DIL's side is taken, less its `native { #include }` blocks, with
    the few C++ bodies written in Rust;
  - the C++ that merged clean (check_base's setter, menu_bar_item's letter);
  - the files that are new in DIL (ripple, wheel_steps, inset_probe,
    text_lines, materialp/base.txt), their native bodies in Rust;
  - materialp's art, gone: it stands on material2's now (base.txt).

    python tools/controls-dev/carry_1225e.py

Run once, after `carry.py`; then `dup_scan.py`.
"""
import io
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", ".."))
CTL = os.path.join(ROOT, "controls")
DIL = os.path.normpath(os.path.join(ROOT, "..", "dil", "dil", "controls"))
bad = 0


def read(path):
    raw = open(path, "rb").read()
    return raw.decode("utf-8").replace("\r\n", "\n"), b"\r\n" in raw


def write(path, text, crlf=False):
    if crlf:
        text = text.replace("\n", "\r\n")
    open(path, "wb").write(text.encode("utf-8"))


def miss(what):
    global bad
    bad += 1
    print("MISS", what)


CONFLICT = re.compile(r"<<<<<<< rdil\n(.*?)=======\n(.*?)>>>>>>> dil-now\n", re.S)
NATIVE_INCLUDES = re.compile(r"native \{\n(?:#include [^\n]*\n)+\}\n\n?")

# DIL's side of a conflict, where it holds C++: what stands there here.
HOLD_WANTED = "    function dil_holdWanted() -> bool native { return self.hears_press_and_hold(); }\n"
RUST = [
    # button_base: only the slop went; the line above it is Rust here.
    ("    function dil_holdWanted() -> bool native { return self.on_pressAndHold_ != nullptr || "
     "self.pressAndHold_signal().connected(); }\n", HOLD_WANTED),
    # editable_tool_bar: dil_setDragged is already here, in Rust, a little further on.
    ("    function dil_setDragged(at: int) native { dil::toolbar_for(&self).set_dragged(at); }\n", ""),
    # menu_item: the two natives.
    ("""    function dil_plain(t: string) -> string reads() native { return dil::mnemonic::shown(t); }
    // The Mac and iOS have no mnemonics (as Menu.dil_letter).
    function dil_mnemonics() -> bool reads() native {
        const char* os_ = dil::platform::os_name();
        return std::strcmp(os_, "osx") != 0 && std::strcmp(os_, "ios") != 0;
    }
""", """    function dil_plain(t: string) -> string reads() native { return rdil_ui::mnemonic::shown(&t); }
    // The Mac and iOS have no mnemonics (as Menu.dil_letter).
    function dil_mnemonics() -> bool reads() native {
        return !matches!(rdil_ui::screen::platform::os_name(self.cx()), "osx" | "ios");
    }
"""),
    # fluent/theme: the two platform facts as they were, and the new question.
    ("""    function platformMenuCascade() -> bool reads() native { return dil::platform::is_desktop(); }
    function platformMenuShowDelay() -> int reads() native { return dil::menu_show_delay_ms(); }
""", """    function platformMenuCascade() -> bool reads() native { return rdil_ui::screen::platform::is_desktop(cx); }
    function platformMenuShowDelay() -> int reads() native { return rdil_ui::screen::platform::menu_show_delay_ms(cx); }
"""),
    ("""        return fill == Theme::buttonColor() || fill == Theme::flatCheckedButtonColor() ||
               fill == Theme::toolButtonHighlightedColor() || fill == Theme::spinBoxColor() ||
               fill == Theme::flatHighlightedButtonColor();
""", """        return fill == Theme::button_color(cx) || fill == Theme::flat_checked_button_color(cx)
            || fill == Theme::tool_button_highlighted_color(cx) || fill == Theme::spin_box_color(cx)
            || fill == Theme::flat_highlighted_button_color(cx);
"""),
]


def settle(rel):
    path = os.path.join(CTL, rel.replace("/", os.sep))
    text, crlf = read(path)
    if "<<<<<<< rdil" not in text:
        return

    def pick(m):
        theirs = NATIVE_INCLUDES.sub("", m.group(2))
        for cxx, rust in RUST:
            theirs = theirs.replace(cxx, rust)
        return theirs

    text = CONFLICT.sub(pick, text)
    if "<<<<<<<" in text or ">>>>>>>" in text:
        miss(rel + ": a conflict is left")
    write(path, text, crlf)
    print("settled", rel)


def replace(rel, old, new):
    path = os.path.join(CTL, rel.replace("/", os.sep))
    text, crlf = read(path)
    if text.count(old) != 1:
        miss("%s: %s" % (rel, old.strip().splitlines()[0][:70]))
        return
    write(path, text.replace(old, new), crlf)


def main():
    # ---- 1. the conflicts ---------------------------------------------------------------
    for d, _, names in os.walk(CTL):
        for n in names:
            if n.endswith(".dil"):
                settle(os.path.relpath(os.path.join(d, n), CTL).replace(os.sep, "/"))

    # ---- 2. C++ that merged clean ---------------------------------------------------------
    # A checkable control's setter is a function here (ButtonBase.dil_setChecked, which
    # dil_joinGroup hands the set): CheckBase says what its own does, with no native.
    replace("common/check_base.dil", """    override function dil_joinGroup() native {
        dil::check_sync(&self, &self, &self.root(),
                        +[](void* p_, bool v_) {
                            auto* s_ = static_cast<decltype(&self)>(p_);
                            if (!v_ && s_->checkState() == 1)
                                s_->set_checkState(0);
                            s_->set_checked(v_);
                        },
                        self.checked(), self.autoExclusive(), self.group());
    }
""", """    override function dil_setChecked(on: bool) {
        if !on && checkState == Dil.PartiallyChecked { checkState = Dil.Unchecked }
        checked = on
    }
""")
    replace("common/menu_bar_item.dil", """        const char* os_ = dil::platform::os_name();
        if (dil::menubar::native() || std::strcmp(os_, "osx") == 0 || std::strcmp(os_, "ios") == 0)
            return std::string();
        return dil::mnemonic::letter(t);
""", """        if rdil_ui::menubar::native(self.cx()) || matches!(rdil_ui::screen::platform::os_name(self.cx()), "osx" | "ios") {
            return String::new();
        }
        return rdil_ui::mnemonic::letter(&t).to_string();
""")

    # ---- 3. the files new in DIL -----------------------------------------------------------
    NEW = {
        "common/ripple.dil": [],
        "common/wheel_steps.dil": [("""        double acc_ = self.dil_wheelAcc();
        const int n_ = dil::wheel_steps(acc_, notches);
        self.set_dil_wheelAcc(acc_);
        return n_;
""", """        let (n, acc) = rdil_ui::input::wheel_steps(self.dil_wheel_acc_(), notches);
        self.set_dil_wheel_acc_(acc);
        return n;
""")],
        "common/inset_probe.dil": [("""        self.set_clear(dil::screen::inset_clear(&self.root()));
""", """        let me = self.dil_root_item();
        let clear = rdil_ui::screen::inset_clear(self.cx(), me);
        self.set_clear(clear);
""")],
        "common/text_lines.dil": [("""        // (characters, not bytes: a UTF-8 continuation byte is no character)
        const auto len_ = [](const std::string& s_) {
            size_t n_ = 0;
            for (const unsigned char ch_ : s_)
                n_ += (ch_ & 0xC0) != 0x80;
            return n_;
        };
        size_t most_ = 0;
        for (const std::string& t_ : texts)
            most_ = std::max(most_, len_(t_));
        std::string lines_;
        int         taken_ = 0;
        for (const std::string& t_ : texts)
            if (taken_ < 24 && len_(t_) * 3 >= most_ * 2)
            {
                if (taken_ > 0)
                    lines_ += '\\n';
                lines_ += t_;
                ++taken_;
            }
        return lines_;
""", """        // (characters, not bytes)
        let most = texts.iter().map(|t| t.chars().count()).max().unwrap_or(0);
        let mut lines = String::new();
        let mut taken = 0;
        for t in texts.iter() {
            if taken < 24 && t.chars().count() * 3 >= most * 2 {
                if taken > 0 {
                    lines.push('\\n');
                }
                lines.push_str(t);
                taken += 1;
            }
        }
        return lines;
""")],
    }
    for rel, bodies in NEW.items():
        src, _ = read(os.path.join(DIL, rel.replace("/", os.sep)))
        src = NATIVE_INCLUDES.sub("", src)
        for cxx, rust in bodies:
            if src.count(cxx) != 1:
                miss(rel + ": its C++ body is not as this script has it")
            src = src.replace(cxx, rust)
        write(os.path.join(CTL, rel.replace("/", os.sep)), src)
        print("new", rel)
    write(os.path.join(CTL, "materialp", "base.txt"), "material2\n")

    # ---- 4. materialp's art, which is material2's -------------------------------------------
    for n in ("button_background", "check_indicator", "delegate_background", "elevation_shadow", "pane_background",
              "popup_background", "radio_indicator", "range_groove", "slider_groove", "state_layer", "text_field_box",
              "tool_bar_background"):
        p = os.path.join(CTL, "materialp", n + ".dil")
        if os.path.exists(p):
            os.remove(p)
            print("gone materialp/" + n + ".dil")

    # ---- a look for what should not be here ------------------------------------------------
    for d, _, names in os.walk(CTL):
        for n in names:
            if not n.endswith(".dil"):
                continue
            text, _ = read(os.path.join(d, n))
            code = re.sub(r"//[^\n]*", "", text)
            rel = os.path.relpath(os.path.join(d, n), CTL).replace(os.sep, "/")
            for sign in ("dil::", "static_cast<", "std::", "#include", "<<<<<<<", "dil_wheelSteps", "dil_slop(",
                         "dil_askInset", "dil_longestText"):
                if sign in code:
                    miss("%s still has `%s`" % (rel, sign))
    print("done, %d to look at" % bad)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
