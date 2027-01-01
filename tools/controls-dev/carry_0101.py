#!/usr/bin/env python3
"""The by-hand part of carrying DIL's controls audit of 2027-01-01 (run after carry.py):
dialog.dil's two conflicts -- no #include block here, and the first-field search in Rust."""
import os

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.normpath(os.path.join(HERE, "..", ".."))
p = os.path.join(RUST, "controls", "common", "dialog.dil")
raw = open(p, "rb").read()
crlf = b"\r\n" in raw
s = raw.replace(b"\r\n", b"\n").decode("utf-8")


def between(s, start):
    a = s.index("<<<<<<< rdil\n", start)
    m = s.index("=======\n", a)
    b = s.index(">>>>>>> dil-now\n", m)
    return a, m, b


# 1: the includes are C++'s.
a, m, b = between(s, 0)
s = s[:a] + s[a + len("<<<<<<< rdil\n"):m] + s[b + len(">>>>>>> dil-now\n"):]

# 2: the field a form starts in.
a, m, b = between(s, 0)
new = '''            // A dialog that is a form starts in its first field instead --
            // a "Rename" is opened to type the new name, and Enter from the
            // field still presses the accepting button (it opened on "Save",
            // a Shift+Tab away from the name; controls audit 2027-01-01). The
            // first field in the content that is shown, enabled and can be
            // typed in; on a desktop only, as the button is: on a phone the
            // focus would raise the keyboard over the dialog just opened.
            let mut field = None;
            if desktop && field_focus {
                let mut stack = vec![column];
                while let Some(it) = stack.pop() {
                    let (open, edit, kids) = match t.get(it) {
                        Some(n) => (
                            n.visible && n.enabled && n.parent.is_none_or(|p| t.shows(p, it)),
                            matches!(n.kind, rdil_ui::Kind::TextInput(_)),
                            n.kids().to_vec(),
                        ),
                        None => (false, false, Vec::new()),
                    };
                    if !open {
                        continue;
                    }
                    if edit {
                        if !t.edit(it).read_only {
                            field = Some(it);
                            break;
                        }
                        continue;
                    }
                    stack.extend(kids.into_iter().rev());
                }
            }
            if let Some(f) = field {
                t.force_active_focus(f);
                self.set_dil_field_on_(true);
            } else if desktop && kind != 0 {
                self.set_dil_default_on_(true);
                let tick = self.dil_default_tick_() + 1;
                self.set_dil_default_tick_(tick);
'''
s = s[:a] + new + s[b + len(">>>>>>> dil-now\n"):]

old = "        let (me, at, footer) = (self.dil_root_item(), self.overlay_parent(), self.footer_holder_item());\n        self.column().popup_content = true;\n"
assert s.count(old) == 1
s = s.replace(old, old + "        let (column, field_focus) = (self.column_item(), self.field_focus());\n")
assert "<<<<<<<" not in s and ">>>>>>>" not in s
out = s.replace("\n", "\r\n") if crlf else s
open(p, "wb").write(out.encode("utf-8"))
print("dialog.dil: resolved")
