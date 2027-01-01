#!/usr/bin/env python3
"""The by-hand part of carrying DIL's fifth controls audit (2027-01-01; run after carry.py,
from the rdil root): the bar ink for an EditableToolBar in rdilc, the refresh gap an app
opens in the runtime, and the docs. Each edit asserts its old text."""
import sys; sys.path.insert(0, "tools/controls-dev")
from edit_lib2 import edit
edit('rdilc/src/sema/material.rs', [(
'''                if self.based_on(f, c, "ToolBar") || self.based_on(f, c, "LargeTopAppBar") {
                    return Some(token);''',
'''                // An EditableToolBar too: its pieces had the page's ink, black on a
                // primary-coloured bar (controls audit 2027-01-01).
                if self.based_on(f, c, "ToolBar") || self.based_on(f, c, "LargeTopAppBar") || self.based_on(f, c, "EditableToolBar") {
                    return Some(token);''')])
edit('crates/rdil-ui/src/flick.rs', [(
'''            // the content rests with the gap open while refreshing
            if holding && self.v.pos < 0.0 && !self.v.flinging {
''',
'''            // the content rests with the gap open while refreshing -- also when the app
            // began the refresh with the list at its top and no pull: the gap stayed shut
            // and the spinner was drawn half above the list's edge (controls audit
            // 2027-01-01). Scrolled down, the list is left where it is.
            if holding && (self.v.pos < 0.0 || (self.refreshing && self.v.pos == 0.0)) && !self.v.flinging {
''')])
edit('crates/rdil-ui/src/flick.rs', [(
'''        let frame = self.frame(id);
        let l = f.pull_look;
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        let thr = (l.threshold * dp).max(1.0);
''',
'''        let frame = self.frame(id);
        let l = f.pull_look;
        // In the gap there is nothing to draw in while it is shut (a refreshing list
        // scrolled down): the spinner stood half over the first row.
        if l.mode == 1 && f.pull < 0.5 {
            return;
        }
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        let thr = (l.threshold * dp).max(1.0);
''')])
edit('docs/controls/02-buttons.md', [(
'''toolbar toggle). A highlighted one takes `Theme.highlightedCheckedButtonColor`
when checked, so it reads differently on and off, and a disabled one stays''',
'''toolbar toggle). A highlighted one takes `Theme.highlightedCheckedButtonColor`
when checked (its label `Theme.highlightedCheckedButtonTextColor`), so it reads differently on and off, and a disabled one stays''')])
edit('docs/controls/editable-toolbar.md', [(
'''| `ghostColor`, `ghostBorderColor` | `Theme.base`, `Theme.accent` | the piece under the pointer while it is dragged |
''',
'''| `ghostColor`, `ghostBorderColor` | `Theme.base`, `Theme.accent` | the piece under the pointer while it is dragged |
| `ghostTextColor` | `Theme.onSurface` | its glyph or name |
'''),(
'''| `glyphSize`, `glyphColor` | 16, `Theme.onSurface` | |''',
'''| `glyphSize`, `glyphColor` | 16, `Theme.toolBarButtonColor` | the ⋯ and ☰ buttons: the bar's button ink |''')])
