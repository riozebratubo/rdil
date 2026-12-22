# R9: the preview's Window elements as windows of their own (DIL's preview:
# install_window_elements(..., popups windowed: false)): the host's Natives with the
# Window host alone, its class registered by the world with a procedure of the world's,
# unregistered when the world stops (the procedure goes with the DLL).
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'


def patch(path, pairs):
    p = f'{root}/{path}'
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (path, old[:80])
        s = s.replace(old, new, 1)
    open(p, 'w', encoding='utf-8').write(s)


patch('preview/world/src/world.rs', [
    ('''pub struct World {
    pub hwnd: Hwnd,''', '''pub struct World {
    pub hwnd: Hwnd,
    /// Window elements in windows of their own (popups stay drawn over the device)
    natives: rdil_host_windows::windows::Natives,
    cursors: rdil_host_windows::win32::Cursors,'''),
    ('''        let panel_session = cx.tree.new_session();
''', '''        let panel_session = cx.tree.new_session();
        // a Window element opens as a window of its own, owned by the preview's
        let natives = rdil_host_windows::windows::Natives::new(hwnd);
        natives.install_windows(&mut cx);
        w::register_class(rdil_host_windows::windows::CLASS, crate::native_proc, w::ClassOptions { exe_icon: true, own_dc: true, double_clicks: false });
'''),
    ('''        let mut world = World {
            hwnd,''', '''        let mut world = World {
            hwnd,
            natives,
            cursors: rdil_host_windows::win32::Cursors::default(),'''),
    ('''        if let Some(mut s) = self.screen.take() {
            s.destroy(&mut self.cx);
        }
        if let Some(mut p) = self.panel.take() {''', '''        self.natives.destroy_all(&mut self.cx, &mut self.cursors);
        w::unregister_class(rdil_host_windows::windows::CLASS);
        if let Some(mut s) = self.screen.take() {
            s.destroy(&mut self.cx);
        }
        if let Some(mut p) = self.panel.take() {'''),
    ('''    pub fn message(&mut self, m: &Msg) -> Option<isize> {''', '''    /// A message of a Window element's own window.
    pub fn native_message(&mut self, m: &mut Msg) -> w::Reply {
        let h = m.hwnd();
        let Some(k) = self.natives.find(h) else { return w::Reply::Default };
        let (msg, wp, lp) = (m.msg(), m.wp(), m.lp());
        let (mut dirty, mut sizing) = (false, None);
        let scale = self.desktop.scale();
        self.natives.on_message(&mut self.cx, k, h, msg, wp, lp, Some(m), scale, 96, &mut self.cursors, &mut dirty, &mut sizing)
    }

    pub fn message(&mut self, m: &Msg) -> Option<isize> {'''),
    ('''        self.draw_build_error(t);
        self.draw_panel(t);''', '''        self.draw_build_error(t);
        self.draw_panel(t);
        self.draw_windows(t);'''),
    ('''    /// What the panel asked for, done now that the frame is over.''', '''    /// Each Window element's own window, in a frame of its own, at the device's scale.
    fn draw_windows(&mut self, t: f64) {
        let any = self.natives.any() || !self.natives.shared.borrow().reqs_empty();
        let Some(screen) = self.screen.as_deref_mut() else { return };
        if !any {
            return;
        }
        self.natives.take_requests(&mut self.cx, &mut self.cursors);
        let bg = rdil_ui::screen::window_look(&self.cx).window;
        let scale = self.desktop.scale();
        self.natives.draw(&mut self.cx, screen, self.hwnd, &self.surface, scale, 96, t, self.dt as f32, bg, &mut self.cursors);
        rdil_render::font::set_frame_scale(scale);
    }

    /// What the panel asked for, done now that the frame is over.'''),
])

patch('preview/world/src/lib.rs', [
    ('''/// See rdil_preview_abi::StartFn.''', '''/// A Window element's own window's procedure (the world's: the host's class, registered
/// by the world). A message that comes while a frame has the world goes to DefWindowProc.
fn native_proc(m: &mut Msg) -> w::Reply {
    WORLD.with(|cell| match cell.try_borrow_mut() {
        Ok(mut g) => g.as_mut().map_or(w::Reply::Default, |wd| wd.native_message(m)),
        Err(_) => w::Reply::Default,
    })
}

/// See rdil_preview_abi::StartFn.'''),
])
