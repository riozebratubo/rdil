# R9 (multiwin's Popup in a window of its own sat 20 px off DIL's): Popup::where_to placed
# Center and Point, and capped a natural width, by the room (the monitor's work area when
# the popup has a window) where DIL's Popup::where uses c.bounds (the frame that opened
# it). Around carries both now.
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
p = f'{root}/crates/rdil-ui/src/popup.rs'
s = open(p, encoding='utf-8').read()


def sub(old, new, n=1):
    global s
    assert s.count(old) == n, (old[:70], s.count(old))
    s = s.replace(old, new)


sub('''struct Around {
    scale: f32,
    bounds: Rect,''', '''struct Around {
    scale: f32,
    /// the room it may use (the monitor's work area for a popup with a window of its own)
    bounds: Rect,
    /// the frame that opened it (DIL's c.bounds): where Center and Point are measured from
    view: Rect,''')
sub('''        let Around { scale, bounds, anchor, beside, rtl } = *a;''', '''        let Around { scale, bounds, view, anchor, beside, rtl } = *a;''')
sub('''                scale: if c.scale > 0.0 { c.scale } else { 1.0 },
                bounds: c.bounds,
                anchor,''', '''                scale: if c.scale > 0.0 { c.scale } else { 1.0 },
                bounds: c.bounds,
                view: c.bounds,
                anchor,''')
sub('''        Around { scale: if c.scale > 0.0 { c.scale } else { 1.0 }, bounds, anchor, beside, rtl: rdil_text::i18n::is_rtl(&rdil_text::i18n::current_language()) }''', '''        Around { scale: if c.scale > 0.0 { c.scale } else { 1.0 }, bounds, view: c.bounds, anchor, beside, rtl: rdil_text::i18n::is_rtl(&rdil_text::i18n::current_language()) }''')
sub('''        Around { scale: 1.0, bounds: Rect::new(0.0, 0.0, 400.0, 600.0), anchor, beside: anchor, rtl: false }''', '''        Around { scale: 1.0, bounds: Rect::new(0.0, 0.0, 400.0, 600.0), view: Rect::new(0.0, 0.0, 400.0, 600.0), anchor, beside: anchor, rtl: false }''')
sub('''            Place::Center => {
                px = bounds.x + (bounds.w - w) * 0.5;
                py = bounds.y + (bounds.h - h) * 0.5;
            }
            Place::Point => {
                px = bounds.x + self.x * scale;
                py = bounds.y + self.y * scale;
            }''', '''            Place::Center => {
                px = view.x + (view.w - w) * 0.5;
                py = view.y + (view.h - h) * 0.5;
            }
            Place::Point => {
                px = view.x + self.x * scale;
                py = view.y + self.y * scale;
            }''')
sub('''            con.max_w = con.max_w.min((bounds.w - 2.0 * margin * scale).max(1.0));''', '''            con.max_w = con.max_w.min((view.w - 2.0 * margin * scale).max(1.0));''')
open(p, 'w', encoding='utf-8').write(s)
