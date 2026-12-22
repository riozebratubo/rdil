//! Loader (dil_loader.cpp): an Item holding the one element its sourceComponent makes, which
//! the generated code makes and drops. Unless it is given a size it is as big as that
//! element; given one on an axis, the element takes it.

use crate::Cx;
use crate::container::Container;
use crate::input::{Args, Dispatch, Fire};
use crate::item::{ItemId, Kind, Tree};
use crate::values::{Constraints, Ctx, Rect, SizeMode};

/// Loader.status
pub const NULL: i32 = 0;
pub const READY: i32 = 1;

rdil_core::optional!(Loader);

#[derive(Clone, Copy, Debug, Default)]
pub struct Loader {
    /// onLoaded: once a new element has been made, in the tick of that frame.
    pub on_loaded: Option<Fire>,
    /// a Host's onAction (dynamic.rs)
    pub on_action: Option<Fire>,
    status: i32,
    /// a new element is waiting to say so
    fire: bool,
}

impl Loader {
    pub fn status(&self) -> i32 {
        self.status
    }
}

impl Tree {
    pub fn new_loader(&mut self) -> ItemId {
        <Loader as rdil_core::used::Optional>::used().set();
        let id = self.create(Kind::Loader(Container::default(), Loader::default()));
        if let Some(n) = self.get_mut(id) {
            n.w_mode = SizeMode::Content;
            n.h_mode = SizeMode::Content;
        }
        id
    }

    /// The Loader's own, for generated code.
    pub fn ldr(&mut self, id: ItemId) -> &mut Loader {
        match self.get_mut(id).map(|n| &mut n.kind) {
            Some(Kind::Loader(_, l)) => l,
            _ => panic!("a Loader"),
        }
    }

    /// From the generated code, once it has made or removed the element: whether there is
    /// one now, and whether it was just made.
    pub fn set_loaded(&mut self, id: ItemId, has: bool, made: bool) {
        let l = self.ldr(id);
        l.status = if has { READY } else { NULL };
        if has && made {
            l.fire = true;
            self.want_next_frame(); // onLoaded runs in a tick
            // ...which a hidden Loader is not given: it says onLoaded anyway.
            if !self.loaders_waiting.contains(&id) {
                self.loaders_waiting.push(id);
            }
        }
    }

    #[inline(always)]
    pub(crate) fn loader_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, r: Rect, d: Dispatch<'_>) {
        if <Loader as rdil_core::used::Optional>::used().on() {
            Tree::loader_arrange_made(cx, id, c, r, d)
        }
    }

    fn loader_arrange_made(cx: &mut Cx, id: ItemId, c: &Ctx, r: Rect, d: Dispatch<'_>) {
        let Some(n) = cx.tree.get(id) else { return };
        let anchored_w = n.anchors.as_ref().is_some_and(|a| a.left.is_set() && a.right.is_set());
        let anchored_h = n.anchors.as_ref().is_some_and(|a| a.top.is_set() && a.bottom.is_set());
        let fill_w = n.w_mode != SizeMode::Content || n.layout.as_ref().is_some_and(|l| l.fill_w == 1) || anchored_w;
        let fill_h = n.h_mode != SizeMode::Content || n.layout.as_ref().is_some_and(|l| l.fill_h == 1) || anchored_h;
        if !fill_w && !fill_h {
            Tree::container_arrange(cx, id, c, r, d);
            return;
        }
        let (pass_mirror, pass_inherit) = (n.pass_mirror, n.pass_inherit);
        if let Some(n) = cx.tree.get_mut(id) {
            n.frame = r;
        }
        let child = Constraints { max_w: r.w, max_h: r.h, reference: true, ..Constraints::default() };
        // by index: arranging may make into this container
        let mut i = 0;
        while let Some(k) = cx.tree.child_at(id, i) {
            i += 1;
            if cx.tree.get(k).is_none_or(|n| !n.laid_out()) {
                continue;
            }
            let s = cx.tree.measure(k, c, child);
            let Some(n) = cx.tree.get_mut(k) else { continue };
            n.resolve_mirror(pass_mirror, pass_inherit);
            let to = Rect::new(r.x + n.x, r.y + n.y, if fill_w { r.w - n.x } else { s.w }, if fill_h { r.h - n.y } else { s.h });
            Tree::arrange_to(cx, k, c, to, &mut *d);
        }
    }
}

/// onLoaded, if a new element is waiting to say so.
#[inline(always)]
pub(crate) fn fire_loaded(cx: &mut Cx, id: ItemId, d: Dispatch<'_>) {
    if <Loader as rdil_core::used::Optional>::used().on() {
        fire_loaded_made(cx, id, d)
    }
}

fn fire_loaded_made(cx: &mut Cx, id: ItemId, d: Dispatch<'_>) {
    let Some(Kind::Loader(_, l)) = cx.tree.get_mut(id).map(|n| &mut n.kind) else { return };
    if !std::mem::take(&mut l.fire) {
        return;
    }
    if let Some(f) = l.on_loaded {
        d(cx, f, &mut Args::None);
    }
}

/// The Loaders the tree's tick did not reach -- a hidden one -- say onLoaded all the same.
/// Called after the tick.
pub(crate) fn tick_unreached(cx: &mut Cx, c: &Ctx, d: Dispatch<'_>) {
    // by index: what a handler asks for meanwhile is delivered in this sweep
    let mut i = 0;
    while let Some(&id) = cx.tree.loaders_waiting.get(i) {
        i += 1;
        // a Host loads its source whether or not it is shown, as Loader does
        if cx.tree.hosts.contains_key(&id) {
            crate::dynamic::host_tick(cx, id, c);
        }
        fire_loaded(cx, id, &mut *d);
        cx.tree.font_tick(id, c); // a FontLoader waiting for its tick
    }
    cx.tree.loaders_waiting.clear();
}
