# R9: the app window's hooks (show/hide/shown/quit, for a tray) and a new Window's held
# first showing (rdil_ui::window::hold_first_show), into the host.
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'


def patch(path, pairs):
    p = f'{root}/{path}'
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (path, old[:80])
        s = s.replace(old, new, 1)
    open(p, 'w', encoding='utf-8').write(s)


patch('crates/rdil-host-windows/src/app.rs', [
    ('''        let next = self.natives.draw(&mut self.cx, screen, self.hwnd, main, self.desktop.scale(), self.dpi, now, self.dt, bg, &mut self.cursors);
        if next {
            self.next = true;
        }''', '''        let next = self.natives.draw(&mut self.cx, screen, self.hwnd, main, self.desktop.scale(), self.dpi, now, self.dt, bg, &mut self.cursors);
        if next {
            self.next = true;
        }
        // a new window held back (hold_first_show): looked at again when its hold ends
        if let Some(t) = self.natives.held_at.take() {
            self.at = self.at.min(t);
        }'''),
    ('''        l.ime.install(hwnd);
''', '''        l.ime.install(hwnd);
        // the app's window for a tray icon: show, hide, shown, quit past close-hides
        rdil_ui::app_window::install(&mut l.cx, rdil_ui::app_window::Hooks { show: Some(app_window_show), hide: Some(app_window_hide), shown: Some(app_window_shown), quit: Some(quit) });
'''),
    ('''// ---- the entry -----------------------------------------------------------------------------
''', '''fn main_hwnd() -> Hwnd {
    MAIN_HWND.with(Cell::get)
}

fn app_window_show() {
    let h = main_hwnd();
    if h.is_null() {
        return;
    }
    w::show_window(h, if w::is_iconic(h) { w::SW_RESTORE } else { w::SW_SHOW });
    w::set_foreground(h);
    request_frame_from_anywhere();
}

fn app_window_hide() {
    let h = main_hwnd();
    if !h.is_null() {
        w::show_window(h, w::SW_HIDE);
    }
}

fn app_window_shown() -> bool {
    let h = main_hwnd();
    !h.is_null() && w::is_visible(h) && !w::is_iconic(h)
}

// ---- the entry -----------------------------------------------------------------------------
'''),
])

patch('crates/rdil-host-windows/src/windows.rs', [
    ('''    pub titles_dark: bool,
}''', '''    pub titles_dark: bool,
    /// when a held new window is to be looked at again (seconds, the loop's clock)
    pub held_at: Option<f64>,
}'''),
    ('''            // closed by its own frame (a menu item chosen)
            if self.wins[i].dead || self.wins[i].hwnd.is_null() {
                self.wins[i].dl = dl;
                continue;
            }''', '''            // closed by its own frame (a menu item chosen)
            if self.wins[i].dead || self.wins[i].hwnd.is_null() {
                self.wins[i].dl = dl;
                continue;
            }
            // not up yet, and the app holds new windows (hold_first_show): built, not drawn
            // or shown until the hold ends -- then drawn whole, with what it waited for
            if !self.wins[i].shown && !self.wins[i].is_popup() {
                let held = rdil_ui::window::first_show_held_ms(cx, self.wins[i].hwnd.0 as u64);
                if held > 0 {
                    self.wins[i].stale = true;
                    self.wins[i].dl = dl;
                    let t = now + f64::from(held) / 1000.0;
                    self.held_at = Some(self.held_at.map_or(t, |a| a.min(t)));
                    crate::app::start_mark(&format!("a new window held {held} ms more"));
                    continue;
                }
            }'''),
])
