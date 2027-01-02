//! Grabbing an element to an image file (DIL's dil_grab.h/.cpp: grabToImage()
//! + saveToFile()).
//!
//! ```text
//! rdil_ui::grab::grab_to_file(self.base.painted.item(), "/.../export.png", 0.0, 0.0, Box::new(|ok| ..));
//! ```
//!
//! At the end of the frame it is asked in (the end of the screen's build(), D89), the element
//! is laid out at w x h dp (0 or less: its own size), painted into a draw list of its own at
//! the screen's density -- so a 1200 x 800 dp element on a 2.75x phone is a 3300 x 2200
//! picture, as sharp as the screen -- drawn off screen and read back. A hidden element is
//! drawn all the same (an exporter nobody sees is the point), and is left as it was: its
//! frame and its `visible` are put back. The pixels are encoded by the path's extension
//! (rdil_image::encode: .png, or .jpg / .jpeg) on a worker thread, and `done(ok)` runs on
//! the frame thread when the file is written.
//!
//! Frame thread only. The waiting grabs are the frame thread's (D89, as D25's picture
//! cache): what asks for one -- a painted element's own function -- holds no context.

use crate::cx::Cx;
use crate::input::Dispatch;
use crate::item::{ItemId, Tree};
use crate::values::{Constraints, Ctx, Rect};
use rdil_core::post::PostHost;
use rdil_render::draw::{ClipRect, DrawList};
use std::cell::RefCell;

/// What runs when the file is written (or the grab failed): on the frame thread.
pub type Done = Box<dyn FnOnce(bool)>;

struct Job {
    item: Option<ItemId>,
    path: String,
    w_dp: f32,
    h_dp: f32,
    done: Done,
}

/// A grab whose draw list is recorded but whose readback the backend refused (a recording
/// backend inside its frame): tried again at the next run, before anything else.
struct Deferred {
    dl: DrawList,
    w: i32,
    h: i32,
    path: String,
    done: Done,
}

#[derive(Default)]
struct Grabs {
    jobs: Vec<Job>,
    deferred: Vec<Deferred>,
    /// what each encode on its way will call, by ticket
    waiting: Vec<(u64, Done)>,
    ticket: u64,
}

/// What the end of every frame calls ([`end_of_frame`]): set by the first grab asked for,
/// so an app that grabs nothing links none of this, nor the encoders (DIL's
/// set_frame_grab_hook).
type Hook = fn(&mut Cx, &Ctx, Dispatch<'_>);

thread_local! {
    static GRABS: RefCell<Grabs> = RefCell::new(Grabs::default());
    static HOOK: std::cell::Cell<Option<Hook>> = const { std::cell::Cell::new(None) };
}

/// At the end of the screen's build() (generated code calls it): the waiting grabs run,
/// once one was ever asked for.
#[inline]
pub fn end_of_frame(cx: &mut Cx, frame: &Ctx, d: Dispatch<'_>) {
    // Who can be seen, with the places this frame gave them (sight.rs; DIL's dil::end()
    // looks there too).
    cx.tree.sight_look();
    if let Some(run) = HOOK.with(std::cell::Cell::get) {
        run(cx, frame, d);
    }
}

/// Asks for `item` to be drawn into the image file `path` at the end of this frame.
/// `None` -- an element not in a tree yet -- fails, through `done`, then.
pub fn grab_to_file(item: Option<ItemId>, path: &str, w_dp: f32, h_dp: f32, done: Done) {
    // (what asks is a handler or a function inside the frame's build: the run at its end
    // takes it, as DIL's at dil::end())
    HOOK.with(|h| h.set(Some(run)));
    GRABS.with(|g| g.borrow_mut().jobs.push(Job { item, path: path.to_string(), w_dp, h_dp, done }));
}

/// Whether a grab waits for the end of a frame.
pub fn pending() -> bool {
    GRABS.with(|g| {
        let g = g.borrow();
        !g.jobs.is_empty() || !g.deferred.is_empty()
    })
}

/// A grab done: its `done(ok)` from the frame thread, at the next posted run (DIL's
/// finish(), through dil::post).
fn finish(cx: &mut Cx, done: Done, ok: bool) {
    cx.posted().post_local(move |_: &mut Cx| done(ok));
}

/// Encoded on a worker thread: a 3300 x 2200 PNG takes a while.
fn encode_async(cx: &mut Cx, rgba: Vec<u8>, w: i32, h: i32, path: String, done: Done) {
    let ticket = GRABS.with(|g| {
        let mut g = g.borrow_mut();
        g.ticket += 1;
        let t = g.ticket;
        g.waiting.push((t, done));
        t
    });
    let poster = cx.posted().poster();
    std::thread::spawn(move || {
        let ok = rdil_image::encode::write_image_file(&path, &rgba, w, h, 90);
        poster.post(move |_cx: &mut Cx| {
            let done = GRABS.with(|g| {
                let mut g = g.borrow_mut();
                let at = g.waiting.iter().position(|(t, _)| *t == ticket)?;
                Some(g.waiting.swap_remove(at).1)
            });
            if let Some(done) = done {
                done(ok);
            }
        });
    });
}

/// At the end of the screen's build(): every grab asked for, drawn and read back.
fn run(cx: &mut Cx, frame: &Ctx, d: Dispatch<'_>) {
    if !pending() {
        return;
    }
    let (jobs, deferred) = GRABS.with(|g| {
        let mut g = g.borrow_mut();
        (std::mem::take(&mut g.jobs), std::mem::take(&mut g.deferred))
    });
    // refused by the backend last time: outside its frame now
    for df in deferred {
        let mut rgba = Vec::new();
        if rdil_render::gpu::render_to_rgba(&df.dl, df.w, df.h, &mut rgba) {
            encode_async(cx, rgba, df.w, df.h, df.path, df.done);
        } else {
            finish(cx, df.done, false);
        }
    }
    for j in jobs {
        let Some(id) = j.item.filter(|&id| cx.tree.get_mut(id).is_some()) else {
            finish(cx, j.done, false); // gone, or never in a tree
            continue;
        };
        let scale = if frame.scale > 0.0 { frame.scale } else { 1.0 };
        // Its own size: what it measures to with nothing around it -- the width and height
        // it was written with (a hidden exporter has never been laid out, so its frame
        // says nothing).
        let saved = cx.tree.frame(id);
        let (mut own_w, mut own_h) = (saved.w, saved.h);
        if j.w_dp <= 0.0 || j.h_dp <= 0.0 {
            let m = cx.tree.measure(id, frame, Constraints::default());
            if m.w > 0.0 {
                own_w = m.w;
            }
            if m.h > 0.0 {
                own_h = m.h;
            }
        }
        let w_px = if j.w_dp > 0.0 { j.w_dp * scale } else { own_w };
        let h_px = if j.h_dp > 0.0 { j.h_dp * scale } else { own_h };
        let (w, h) = (w_px.round() as i32, h_px.round() as i32);
        if w <= 0 || h <= 0 {
            finish(cx, j.done, false);
            continue;
        }

        let visible = std::mem::replace(&mut cx.tree.n(id).visible, true);
        // The picture is the display while it is drawn: a layer is cut to the display,
        // and the window's would cut an export wider or taller than the window at its edge.
        let whole = Rect::new(0.0, 0.0, w as f32, h as f32);
        let shown = cx.tree.swap_display(whole);
        let mut dl = DrawList::default();
        dl.begin(ClipRect { x0: 0.0, y0: 0.0, x1: w as f32, y1: h as f32 });
        let c = Ctx { bounds: whole, ..*frame };
        let con = Constraints { min_w: w as f32, max_w: w as f32, min_h: h as f32, max_h: h as f32, ..Constraints::default() };
        cx.tree.measure(id, &c, con);
        Tree::arrange_to(cx, id, &c, whole, &mut *d);
        Tree::render(cx, id, &c, &mut dl, &mut *d);
        cx.tree.swap_display(shown);

        cx.tree.n(id).visible = visible;
        Tree::arrange_to(cx, id, frame, saved, &mut *d);

        let mut rgba = Vec::new();
        if !rdil_render::gpu::render_to_rgba(&dl, w, h, &mut rgba) {
            // inside a recording backend's frame: kept, and read back at the next run
            GRABS.with(|g| g.borrow_mut().deferred.push(Deferred { dl, w, h, path: j.path, done: j.done }));
            cx.tree.want_next_frame();
            continue;
        }
        encode_async(cx, rgba, w, h, j.path, j.done);
    }
}
