# R9: wires the host's screens list, Window.screen moves and opened files into app.rs /
# platform.rs. One-off; kept as a record of the edit.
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
    ('''pub(crate) enum Request {
    FullScreen(bool),
    KeepAwake(bool),
}''', '''pub(crate) enum Request {
    FullScreen(bool),
    KeepAwake(bool),
    /// the window with this root (None: the main one) to the screen of that index
    MoveToScreen(Option<ItemId>, usize),
}'''),
    ('''    pub(crate) dirty: bool,
''', '''    pub(crate) dirty: bool,
    /// the monitors changed (or were never read): the screens list is read again
    pub(crate) displays_changed: bool,
'''),
    ('''        dirty: true,
        next: false,''', '''        dirty: true,
        displays_changed: true,
        next: false,'''),
    ('''                Request::KeepAwake(on) => {
                    self.keep_awake = on;
                    self.apply_execution_state();
                }''', '''                Request::KeepAwake(on) => {
                    self.keep_awake = on;
                    self.apply_execution_state();
                }
                Request::MoveToScreen(root, i) => {
                    let h = match root {
                        Some(r) if Some(r) != self.screen_root() => self.natives.hwnd_of_root(&self.cx, r),
                        _ => self.hwnd,
                    };
                    if !h.is_null() {
                        crate::screens::move_window(h, i);
                        self.dirty = true;
                    }
                }'''),
    ('''    fn build_frame(&mut self, now: f64) -> u32 {
''', '''    fn build_frame(&mut self, now: f64) -> u32 {
        // the screens there are, and which one each window is on
        let mut wins = vec![(self.hwnd, self.screen_root())];
        wins.extend(self.natives.window_roots(&self.cx));
        crate::screens::check(&mut self.cx, std::mem::take(&mut self.displays_changed), &wins);
'''),
    ('''            w::WM_DISPLAYCHANGE => {
                self.dirty = true;
            }''', '''            w::WM_DISPLAYCHANGE => {
                self.displays_changed = true;
                self.dirty = true;
            }'''),
    ('''                if msg == w::WM_SETTINGCHANGE {
                    rdil_ui::screen::platform::clock_changed(&mut self.cx);
                }''', '''                if msg == w::WM_SETTINGCHANGE {
                    rdil_ui::screen::platform::clock_changed(&mut self.cx);
                    // a work area moved (the taskbar): Screen.desktopAvailable*
                    if wp == w::SPI_SETWORKAREA {
                        self.displays_changed = true;
                    }
                }'''),
    ('''            w::WM_DPICHANGED => {
                self.dpi = ((wp >> 16) & 0xFFFF) as i32;''', '''            w::WM_DPICHANGED => {
                self.dpi = ((wp >> 16) & 0xFFFF) as i32;
                self.displays_changed = true;'''),
])

patch('crates/rdil-host-windows/src/platform.rs', [
    ('''    fn open_url(&mut self, url: &str) -> bool {''', '''    fn move_to_screen(&mut self, root: Option<rdil_ui::ItemId>, screen: usize) {
        self.requests.borrow_mut().push(Request::MoveToScreen(root, screen));
    }

    fn open_url(&mut self, url: &str) -> bool {'''),
])

patch('crates/rdil-host-windows/src/windows.rs', [
    ('''    pub fn any(&self) -> bool {''', '''    /// The host's Windows (not popups) and their content roots, for which screen each is on.
    pub fn window_roots(&self, cx: &Cx) -> Vec<(Hwnd, Option<ItemId>)> {
        self.wins
            .iter()
            .filter(|n| !n.dead && !n.hwnd.is_null())
            .filter_map(|n| n.window().map(|id| (n.hwnd, rdil_ui::window::state(cx, id).and_then(|s| s.root))))
            .collect()
    }

    /// The window showing the Window whose content root is `root`.
    pub fn hwnd_of_root(&self, cx: &Cx, root: ItemId) -> Hwnd {
        self.wins
            .iter()
            .filter(|n| !n.dead)
            .find(|n| n.window().and_then(|id| rdil_ui::window::state(cx, id)).and_then(|s| s.root) == Some(root))
            .map_or(Hwnd::NULL, |n| n.hwnd)
    }

    pub fn any(&self) -> bool {'''),
])

patch('crates/rdil-host-windows/src/lib.rs', [
    ('pub mod platform;\n', 'pub mod platform;\npub mod screens;\n'),
])
