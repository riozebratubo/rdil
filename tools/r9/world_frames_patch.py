# R9: the preview's "frames" readout as DIL's (what the frame asked of the next, the last
# 60 frames' needed / asked, the run's totals) and the zoom shown as DIL shows it.
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
p = f'{root}/preview/world/src/world.rs'
s = open(p, encoding='utf-8').read()


def sub(old, new):
    global s
    assert s.count(old) == 1, old[:80]
    s = s.replace(old, new, 1)


sub('''    frame_ms_worst: f32,
''', '''    frame_ms_worst: f32,
    /// what the frame just drawn asked of the next (DIL's FrameWants): now, or at a time
    wants_next: bool,
    wants_at: f64,
    /// frames a host that listened would have drawn, and frames that asked for the next
    needed: i64,
    asked: i64,
    /// a character a frame: '.' idle, 'd' a deadline or input, 'n' asked for
    need_log: Vec<u8>,
    /// the preview changed something itself; input reached the screen this frame
    poked: bool,
    had_input: bool,
    last_device: Rect,
''')
sub('''            frame_ms_worst: 0.0,
''', '''            frame_ms_worst: 0.0,
            wants_next: false,
            wants_at: f64::INFINITY,
            needed: 0,
            asked: 0,
            need_log: Vec::new(),
            poked: true,
            had_input: false,
            last_device: Rect::default(),
''')
# input reaching the screen
sub('''    fn push(&mut self, session: SessionId, kind: InputKind, id: i32, x: f32, y: f32, t: f64, device: PointerDevice) {
''', '''    fn push(&mut self, session: SessionId, kind: InputKind, id: i32, x: f32, y: f32, t: f64, device: PointerDevice) {
        if session == SessionId::MAIN {
            self.had_input = true;
        }
''')
# after the device's frame: would a host that listened have drawn it, what does it ask
sub('''        self.cx.end_drawn_frame(self.script_seconds(), &dl);
''', '''        self.cx.end_drawn_frame(self.script_seconds(), &dl);
        let now = self.script_seconds();
        let moved = self.device != self.last_device;
        let due = self.wants_next || self.wants_at <= now || self.had_input || self.poked || moved;
        self.last_device = self.device;
        self.poked = false;
        self.had_input = false;
        match self.cx.frame_wanted_in() {
            Some(ms) if ms <= 0.0 => (self.wants_next, self.wants_at) = (true, f64::INFINITY),
            Some(ms) => (self.wants_next, self.wants_at) = (false, now + ms / 1000.0),
            None => (self.wants_next, self.wants_at) = (false, f64::INFINITY),
        }
        if due {
            self.needed += 1;
        }
        if self.wants_next {
            self.asked += 1;
        }
        if self.need_log.len() < 100_000 {
            self.need_log.push(if self.wants_next {
                b'n'
            } else if due {
                b'd'
            } else {
                b'.'
            });
        }
''')
sub('''    fn frames_readout(&self) -> String {
        let n = self.frame_ms.len().max(1) as f32;
        let avg = self.frame_ms.iter().sum::<f32>() / n;
        let max = self.frame_ms.iter().copied().fold(0.0f32, f32::max);
        format!("{} drawn\\ndevice frame: {:.2} ms; last {} avg {avg:.2}, max {max:.2}; worst {:.2}", self.drawn, self.frame_ms_last, self.frame_ms.len(), self.frame_ms_worst)
    }''', '''    fn frames_readout(&self) -> String {
        let now = self.script_seconds();
        let line1 = if self.wants_next {
            "next frame: asked for".to_string()
        } else if self.wants_at.is_finite() {
            format!("next frame: in {:.0} ms", (self.wants_at - now) * 1000.0)
        } else {
            "next frame: not needed".to_string()
        };
        let last: Vec<u8> = self.need_log.iter().rev().take(60).copied().collect();
        let need = last.iter().filter(|&&c| c != b'.').count();
        let ask = last.iter().filter(|&&c| c == b'n').count();
        let n = self.frame_ms.len().max(1) as f32;
        let avg = self.frame_ms.iter().sum::<f32>() / n;
        let max = self.frame_ms.iter().copied().fold(0.0f32, f32::max);
        format!(
            "{line1}\\nlast {}: {need} needed, {ask} asked for the next\\nall: {} drawn, {} needed, {} asked\\ndevice frame: {:.2} ms; last {} avg {avg:.2}, max {max:.2}; worst {:.2}",
            last.len(),
            self.drawn,
            self.needed,
            self.asked,
            self.frame_ms_last,
            self.frame_ms.len(),
            self.frame_ms_worst
        )
    }''')
sub('''        pn.set_zoom_value(cx, &c, (self.zoom as f64 * 1000.0).round() / 1000.0);''', '''        pn.set_zoom_value(cx, &c, self.zoom as f64);''')
# the preview's own changes count as pokes
sub('''    fn run_commands(&mut self) {
        let c = self.device_ctx();
        for cmd in bridge::take() {''', '''    fn run_commands(&mut self) {
        let c = self.device_ctx();
        for cmd in bridge::take() {
            self.poked = true;''')
sub('''    fn apply_sets(&mut self) {
''', '''    fn apply_sets(&mut self) {
        self.poked = true;
''')
open(p, 'w', encoding='utf-8').write(s)
