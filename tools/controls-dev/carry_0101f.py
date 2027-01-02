"""The by-hand part of carrying DIL's ninth controls audit (2027-01-01i) here,
after `carry.py` (60 files clean, three with native bodies in conflict):

  * navigation_bar_base.dil and tab_bar.dil: DIL hands its registry a C++
    lambda; here the registry calls dil_setCurrent(), which gets the lambda's
    new rule -- an index below zero is the current item tapped again
    (-1 - index): a NavigationBar says `activated` for it, a TabBar takes no
    notice.
  * navigation_item.dil: dil_again() in Rust.
  * swipe_delegate.dil: the overlay that takes a screen's children, after this
    side's own Component.onDestruction.
  * crates/rdil-ui/src/nav.rs: tab_button_again(), DIL's dil_nav.cpp one.

    python tools/controls-dev/carry_0101f.py
"""
import re
from pathlib import Path

RUST = Path(__file__).resolve().parents[2]
C = RUST / 'controls' / 'common'


def load(p):
    s = open(p, encoding='utf-8', newline='').read()
    return s.replace('\r\n', '\n'), '\r\n' in s


def save(p, s, crlf):
    assert '<<<<<<<' not in s and '>>>>>>>' not in s, p
    open(p, 'w', encoding='utf-8', newline='').write(s.replace('\n', '\r\n') if crlf else s)


def ours(s, name):
    m = re.search(r'<<<<<<< rdil\n(.*?)=======\n.*?>>>>>>> dil-now\n', s, re.S)
    assert m, name + ': no conflict to settle'
    return s[:m.start()] + m.group(1) + s[m.end():]


def once(s, old, new, name):
    assert s.count(old) == 1, (name, s.count(old), old[:50])
    return s.replace(old, new)


SET = '''        let moved: bool = currentIndex != index
        currentIndex = index
        if moved { activated(index) }
'''

# ---- the navigation bar --------------------------------------------------------
p = C / 'navigation_bar_base.dil'
s, crlf = load(p)
s = once(ours(s, p.name), SET, '''        // The item that is current, tapped again (nav::tab_button_again):
        // -1 - its index.
        if index < 0 {
            activated(-1 - index)
            return
        }
''' + SET, p.name)
save(p, s, crlf)

# ---- the tab bar -----------------------------------------------------------------
p = C / 'tab_bar.dil'
s, crlf = load(p)
s = once(ours(s, p.name), SET, '''        // (a current item tapped again, nav::tab_button_again: a NavigationBar's to say)
        if index < 0 { return }
''' + SET, p.name)
save(p, s, crlf)

# ---- the navigation item -----------------------------------------------------------
p = C / 'navigation_item.dil'
s, crlf = load(p)
s = once(s, '    function dil_again() native { dil::tab_button_again(&self); }\n',
         '''    function dil_again() native {
        let me = self.dil_root_item();
        self.with_dispatch(|cx, d| rdil_ui::nav::tab_button_again(cx, d, me));
    }
''', p.name)
save(p, s, crlf)

# ---- the swipe row ---------------------------------------------------------------
p = C / 'swipe_delegate.dil'
s, crlf = load(p)
m = re.search(r'<<<<<<< rdil\n(.*?)=======\n    Component\.onDestruction: native \{ dil::swipe_left\(&self\); \}\n(.*?)>>>>>>> dil-now\n    \}\n',
              s, re.S)
assert m, 'swipe_delegate.dil: no conflict to settle'
s = s[:m.start()] + m.group(1) + '    }\n' + m.group(2) + '    }\n' + s[m.end():]
save(p, s, crlf)

# ---- the registry ------------------------------------------------------------------
p = RUST / 'crates' / 'rdil-ui' / 'src' / 'nav.rs'
s, crlf = load(p)
if 'pub fn tab_button_again' not in s:
    s = once(s, '''/// A TabBar says which row holds its tabs, and how a clicked tab sets its currentIndex.
''', '''/// The button was tapped while it is its bar's current one already: the bar's set_current is
/// called with -1 - its index, for a bar that says so (a NavigationBar's `activated`; a TabBar
/// takes no notice).
pub fn tab_button_again(cx: &mut Cx, d: Dispatch<'_>, me: ItemId) {
    let Some(b) = cx.nav.button(me) else { return };
    let Some(bar) = bar_of_button(cx, &b) else { return };
    let Some(parent) = parent_of(&cx.tree, b.item) else { return };
    let i = index_in_row(&cx.tree, parent, b.item);
    if i >= 0 && i == bar.current {
        call(cx, d, Some(bar.set_current), Call::new().num(f64::from(-1 - i)));
    }
}

/// A TabBar says which row holds its tabs, and how a clicked tab sets its currentIndex.
''', p.name)
    save(p, s, crlf)
print('settled')
