//! Items a crate outside rdil-ui defines: DIL's `class X : public Item` with measure and
//! paint overridden, for the opt-in elements (DocumentPage in rdil-doc, and the video and
//! PDF pages after it) that rdil-ui must not depend on.
//!
//! The item is an Item (a Container: children, a panel, a clip) with a boxed payload of
//! the crate's own type, which generated code reaches as `cx.tree.cst::<T>(id)`. Its size
//! is the payload's `measure`, what it draws its `paint`, and both are asked again the way
//! DIL's `watch_content` and `watch_paint` have it: a payload that says its content changed
//! is measured again, and one that keeps no paint signature is painted every frame.

use crate::item::{ItemId, Kind, Tree};
use crate::values::{Constraints, Ctx, Rect, Size};
use crate::{Container, Cx};
use rdil_core::Idx;
use rdil_render::draw::DrawList;
use std::any::Any;

/// What an item of another crate does.
pub trait CustomItem: Any {
    /// The intrinsic size, before the common width/height/min/max rules apply (DIL's
    /// measure_content).
    fn measure(&mut self, c: &Ctx, con: Constraints) -> Size;

    /// Draws into its frame, in px.
    fn paint(&mut self, c: &Ctx, dl: &mut DrawList, frame: Rect);

    /// A number that moves whenever what paint() draws does beyond what property writes
    /// mark (a picture landing), so the item is drawn from a recording while it holds.
    /// None: painted afresh every frame.
    fn paint_sig(&self) -> Option<u64> {
        None
    }

    /// Something outside the tree its size depends on may have changed (DIL's
    /// content_changed): true measures it again.
    fn content_changed(&mut self) -> bool {
        false
    }

    /// Once a frame while it is shown (DIL's Item::tick), its frame in px: the frame-clock
    /// time it wants another frame at (DIL's want_frame_at), or None.
    fn tick(&mut self, _c: &Ctx, _frame: Rect) -> Option<f64> {
        None
    }

    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// A custom item's payload, in the tree's store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomId(pub(crate) Idx<Box<dyn CustomItem>>);

impl std::fmt::Debug for dyn CustomItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CustomItem")
    }
}

impl Tree {
    /// An item of another crate's, in no container yet: watched for its content and its
    /// paint.
    pub fn new_custom(&mut self, payload: Box<dyn CustomItem>) -> ItemId {
        let k = CustomId(self.customs.insert(payload));
        let id = self.create(Kind::Custom(Container::default(), k));
        self.watch_content(id);
        self.watch_paint(id);
        id
    }

    fn custom_id(&self, id: ItemId) -> Option<CustomId> {
        match self.get(id)?.kind {
            Kind::Custom(_, k) => Some(k),
            _ => None,
        }
    }

    /// The payload, if the item is one of type T.
    pub fn custom<T: CustomItem>(&self, id: ItemId) -> Option<&T> {
        self.customs.get(self.custom_id(id)?.0)?.as_any().downcast_ref::<T>()
    }

    pub fn custom_mut<T: CustomItem>(&mut self, id: ItemId) -> Option<&mut T> {
        let k = self.custom_id(id)?;
        self.customs.get_mut(k.0)?.as_any_mut().downcast_mut::<T>()
    }

    /// The payload, for generated code: the item is one, by construction.
    pub fn cst<T: CustomItem>(&mut self, id: ItemId) -> &mut T {
        self.custom_mut::<T>(id).expect("a custom item of this type")
    }

    pub(crate) fn custom_measure_content(&mut self, id: ItemId, c: &Ctx, con: Constraints) -> Size {
        let Some(k) = self.custom_id(id) else { return Size::default() };
        self.customs.get_mut(k.0).map_or(Size::default(), |p| p.measure(c, con))
    }

    pub(crate) fn custom_content_changed(&mut self, id: ItemId) -> bool {
        let Some(k) = self.custom_id(id) else { return false };
        self.customs.get_mut(k.0).is_some_and(|p| p.content_changed())
    }

    pub(crate) fn custom_paint_sig(&self, id: ItemId) -> u64 {
        let sig = self.custom_id(id).and_then(|k| self.customs.get(k.0)).and_then(|p| p.paint_sig());
        // none: never the same two frames running
        sig.unwrap_or_else(|| crate::paint::paint_mix(self.frame_serial(), 0x0D0C))
    }

    pub(crate) fn custom_paint(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: crate::input::Dispatch<'_>) {
        let frame = cx.tree.frame(id);
        if let Some(k) = cx.tree.custom_id(id)
            && let Some(p) = cx.tree.customs.get_mut(k.0)
        {
            p.paint(c, dl, frame);
        }
        // what is written inside it, over what it drew
        Tree::paint_kids(cx, id, c, dl, crate::paint::ZPass::All, d);
    }

    pub(crate) fn custom_tick(&mut self, id: ItemId, c: &Ctx) {
        let frame = self.frame(id);
        let Some(k) = self.custom_id(id) else { return };
        let at = self.customs.get_mut(k.0).and_then(|p| p.tick(c, frame));
        if let Some(t) = at {
            self.want_frame_at(t);
        }
    }

    /// An item going away: its payload with it.
    pub(crate) fn custom_forget(&mut self, id: ItemId) {
        if let Some(k) = self.custom_id(id) {
            self.customs.remove(k.0);
        }
    }
}
