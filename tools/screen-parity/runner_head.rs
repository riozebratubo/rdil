
use rdil_render::draw::DrawList;
use rdil_render::font;
use rdil_ui::generated::*;
use std::io::{BufRead, Write};

pub struct Hash {
    h: u64,
    n: u64,
}

impl Hash {
    fn bytes(&mut self, b: &[u8]) {
        for &c in b {
            self.h ^= c as u64;
            self.h = self.h.wrapping_mul(1099511628211);
        }
        self.n += b.len() as u64;
    }
    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    fn f(&mut self, v: f32) {
        self.u32(if v.is_nan() { 0x7FC0_0000 } else { v.to_bits() });
    }
}

fn num(v: &str) -> f64 {
    v.parse().unwrap_or(0.0)
}

/// A string written as hex ("-" is the empty one).
fn text(v: &str) -> String {
    if v == "-" {
        return String::new();
    }
    let b: Vec<u8> = v.as_bytes().chunks(2).filter(|p| p.len() == 2).map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap_or("0"), 16).unwrap_or(0)).collect();
    String::from_utf8_lossy(&b).into_owned()
}

fn frames(t: &Tree, id: ItemId, r: &mut Hash, trace: bool, depth: usize) {
    let f = t.frame(id);
    for v in [f.x, f.y, f.w, f.h] {
        r.f(v);
    }
    if trace {
        eprintln!("{:1$}item {2:08x} {3:08x} {4:08x} {5:08x}", "", depth * 2, f.x.to_bits(), f.y.to_bits(), f.w.to_bits(), f.h.to_bits());
        if t.has_paint_cache(id) {
            eprintln!("{:1$}cache", "", depth * 2);
        }
        // when it last changed how it draws (cache_diff.py compares the frames it moved in)
        eprintln!("{:1$}stamp {2}", "", depth * 2, t.get(id).map_or(0, |n| n.paint_stamp()));
        // what a Text says: a value read at another moment shows here (SCREEN_DETAIL only)
        if let Some(x) = t.text(id) {
            eprintln!("{:1$}text {2}", "", depth * 2, x.text);
        }
    }
    for i in 0..t.child_count(id) {
        if let Some(k) = t.child_at(id, i) {
            frames(t, k, r, trace, depth + 1);
        }
    }
}

/// One script through one screen: `build` is its generated build(), `set` its setters by
/// name.
/// 2026-01-15 12:00:00 UTC: every script's clock starts here and moves with its frames
const TEST_NOW: i64 = 1_768_478_400_000;

fn drive<S>(cx: &mut Cx, root: ItemId, script: &str, build: impl Fn(&mut S, &mut Cx, &Ctx, &mut DrawList), fast: impl Fn(&mut S, &mut Cx, &Ctx, &mut DrawList) -> bool, s: &mut S, set: impl Fn(&mut S, &mut Cx, &Ctx, &str, &str)) -> Hash {
    let trace = std::env::var("SCREEN_DETAIL").is_ok();
    // SCREEN_PAINT_CHECK=1: every replayed recording painted afresh too and compared (a
    // difference is a missing mark), and the differences said at the end
    let check = std::env::var("SCREEN_PAINT_CHECK").is_ok();
    if check {
        cx.tree.set_paint_check(true);
    }
    // SCREEN_NO_PAINT_CACHE=1: every subtree painted the ordinary way, every frame
    if std::env::var("SCREEN_NO_PAINT_CACHE").is_ok() {
        cx.tree.set_paint_caching(false);
    }
    let mut r = Hash { h: 1469598103934665603, n: 0 };
    let mut dl = DrawList::new();
    let mut time = 0.0f64;
    // what a setter between frames is handed: the last frame's context
    let mut last = Ctx { scale: 1.0, dt: 0.016, bounds: Rect::new(0.0, 0.0, 0.0, 0.0), px: 1.0, time, session: Default::default() };
    for line in script.lines() {
        let mut a = line.split_whitespace();
        let Some(op) = a.next() else { continue };
        if trace {
            eprintln!("> {line}");
        }
        match op {
            "set" => {
                let (name, v) = (a.next().unwrap_or(""), a.next().unwrap_or(""));
                set(s, cx, &last, name, v);
            }
            "press" | "move" | "release" | "press2" | "move2" | "release2" => {
                // a finger; the ops ending in 2 are a second one
                let (x, y) = (num(a.next().unwrap_or("0")) as f32, num(a.next().unwrap_or("0")) as f32);
                let id = if op.ends_with('2') { 2 } else { 1 };
                match &op[..1] {
                    "p" => cx.tree.press(id, x, y, time),
                    "m" => cx.tree.pointer_move(id, x, y, time),
                    _ => cx.tree.release(id, x, y, time),
                }
            }
            "wheel" => {
                let mut n = || num(a.next().unwrap_or("0")) as f32;
                let (x, y, dx, dy) = (n(), n(), n(), n());
                cx.tree.wheel(x, y, dx, dy, time);
            }
            "hover" => {
                let (x, y) = (num(a.next().unwrap_or("0")) as f32, num(a.next().unwrap_or("0")) as f32);
                cx.tree.hover(x, y, time);
            }
            "key" => {
                // a key: down, its code, the keys held, what it types ("-" nothing), a repeat
                let mut n = || num(a.next().unwrap_or("0")) as i32;
                let (down, code, mods) = (n() != 0, n(), n());
                let text = a.next().unwrap_or("-").to_string();
                let rep = num(a.next().unwrap_or("0")) != 0.0;
                cx.tree.key(down, code, mods, if text == "-" { "" } else { &text }, rep);
            }
            "leave" => cx.tree.leave(time),
            "plat" => {
                // what a host tells the app
                use rdil_ui::screen::{self, app};
                let what = a.next().unwrap_or("");
                let (x, y) = (num(a.next().unwrap_or("0")), num(a.next().unwrap_or("0")));
                match what {
                    "dark" => screen::set_dark(cx, x != 0.0),
                    "size" => screen::set_size(cx, x as f32, y as f32),
                    "keyboard" => screen::set_keyboard(cx, x as f32),
                    "app" => app::set_state(cx, [app::State::Active, app::State::Inactive, app::State::Suspended, app::State::Hidden][(x as usize).min(3)]),
                    "tap" => screen::notify::deliver_tap(cx, &format!("t{}", x as i32)),
                    _ => {}
                }
            }
            "mods" => cx.tree.set_held_modifiers(num(a.next().unwrap_or("0")) as i32),
            "fast" => {
                // a frame only fast animations asked for: last frame's list, rewritten
                time += 0.016;
                date::test_set_now(TEST_NOW + (time * 1000.0) as i64);
                cx.advance(16.0);
                let c = Ctx { time, ..last };
                let ok = fast(s, cx, &c, &mut dl);
                cx.take_tree_wants(time);
                r.u32(ok as u32);
                if trace {
                    eprintln!("fast: {ok}");
                }
                if ok {
                    for v in dl.vertices() {
                        for x in [v.pos.x, v.pos.y, v.uv.x, v.uv.y] {
                            r.f(x);
                        }
                        r.u32(v.col);
                        if trace {
                            eprintln!("v {:08x} {:08x} {:08x} {:08x} {:08x}", v.pos.x.to_bits(), v.pos.y.to_bits(), v.uv.x.to_bits(), v.uv.y.to_bits(), v.col);
                        }
                    }
                    let d = cx.tree.fast_frame_damage();
                    for x in [d.x0, d.y0, d.x1, d.y1] {
                        r.f(x);
                    }
                    if trace {
                        eprintln!("damage {:08x} {:08x} {:08x} {:08x}", d.x0.to_bits(), d.y0.to_bits(), d.x1.to_bits(), d.y1.to_bits());
                    }
                }
            }
            "frame" => {
                let (w, h, scale) = (num(a.next().unwrap_or("0")) as f32, num(a.next().unwrap_or("0")) as f32, num(a.next().unwrap_or("1")) as f32);
                time += 0.016;
                date::test_set_now(TEST_NOW + (time * 1000.0) as i64);
                cx.advance(16.0);
                let c = Ctx { scale, dt: 0.016, bounds: Rect::new(0.0, 0.0, w, h), px: 1.0, time, session: Default::default() };
                last = c;
                cx.begin_drawn_frame(scale, c.bounds, &mut dl);
                rdil_ui::pictures::wait_for_decodes(); // a background load lands on the same frame each run
                build(s, cx, &c, &mut dl);
                cx.end_drawn_frame(time, &dl);
                frames(&cx.tree, root, &mut r, trace, 0);
                for v in dl.vertices() {
                    for x in [v.pos.x, v.pos.y, v.uv.x, v.uv.y] {
                        r.f(x);
                    }
                    r.u32(v.col);
                    if trace {
                        eprintln!("v {:08x} {:08x} {:08x} {:08x} {:08x}", v.pos.x.to_bits(), v.pos.y.to_bits(), v.uv.x.to_bits(), v.uv.y.to_bits(), v.col);
                    }
                }
                for &i in dl.indices() {
                    r.u32(i);
                }
                for k in dl.commands() {
                    if k.elem_count == 0 {
                        continue;
                    }
                    for x in [k.clip.x0, k.clip.y0, k.clip.x1, k.clip.y1] {
                        r.f(x);
                    }
                    r.u32(k.tex);
                    r.u32(k.idx_offset);
                    r.u32(k.elem_count);
                    if trace {
                        eprintln!("cmd {:08x} {:08x} {:08x} {:08x} tex {} at {} count {}", k.clip.x0.to_bits(), k.clip.y0.to_bits(), k.clip.x1.to_bits(), k.clip.y1.to_bits(), k.tex, k.idx_offset, k.elem_count);
                    }
                }
                if trace {
                    let k = cx.tree.paint_cache_counters();
                    eprintln!("caches: replayed {} recorded {} culled {} miss {} {} {} epochs {}", k.replayed, k.recorded, k.culled, k.miss_stamp, k.miss_context, k.miss_watch, k.epochs);
                    eprintln!("frame: {} vertices {} indices hash {:016x}", dl.vertices().len(), dl.indices().len(), r.h);
                }
            }
            _ => {}
        }
    }
    if check {
        for m in cx.tree.paint_mismatches() {
            eprintln!("paint mismatch: {:?} kinds {:?} cached {} fresh {}", m.item, cx.tree.kinds_of(m.item), m.vtx_cached, m.vtx_fresh);
        }
    }
    r
}

fn main() {
    rdil_render::gpu::init(); // the null GPU: the atlas has pages, so glyphs are drawn
    // the faces a Text draws with, the same files as the C++ runner
    let dir = format!("{}\\Fonts\\", std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string()));
    let regular = font::load_file(&format!("{dir}arial.ttf"));
    font::register_face("Arial", 400, false, regular);
    font::register_face("Arial", 700, false, font::load_file(&format!("{dir}arialbd.ttf")));
    font::register_face("Arial", 400, true, font::load_file(&format!("{dir}ariali.ttf")));
    font::set_default(regular, 16.0);
    font::set_default_family("Arial");
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.unwrap_or_default();
        let line = line.trim_end_matches('\r').trim_start_matches('\u{feff}');
        let Some((name, path)) = line.split_once(' ') else { continue };
        let Ok(script) = std::fs::read_to_string(path) else {
            let _ = writeln!(out, "{line} unreadable");
            continue;
        };
        match run_screen(name, &script) {
            Some(r) => {
                let _ = writeln!(out, "{line} R {}:{:016x}", r.n, r.h);
            }
            None => {
                let _ = writeln!(out, "{line} no such screen");
            }
        }
        let _ = out.flush();
    }
}
