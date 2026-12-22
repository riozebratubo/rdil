//! The components a build knows by name (DIL's dil_registry.h, what `dilc --registry`
//! writes): the table `rdilc::build::app` writes into `dil_registry.rs` when asked, which
//! the preview picks a screen out of by component name or by .dil file name, and the
//! `global X reflect` globals it lists beside them.

use crate::cx::Cx;
use crate::generated::Component;
use crate::input::Dispatch;
use crate::reflect::{PropInfo, Reflect, Value};
use crate::values::Ctx;
use crate::ItemId;
use rdil_render::draw::DrawList;

/// A component whatever its type: what a host holds a screen it picked by name as.
pub trait AnyComponent {
    fn build(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList);
    fn fast_frame(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList) -> bool;
    fn root(&self) -> ItemId;
    fn destroy(&mut self, cx: &mut Cx);
    fn window_frame(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList, root: ItemId);
    fn dispatch_with(&mut self, cx: &mut Cx, c: &Ctx, f: &mut dyn FnMut(&mut Cx, Dispatch<'_>));
    fn reflect(&self) -> Option<&dyn Reflect>;
    fn reflect_mut(&mut self) -> Option<&mut dyn Reflect>;
}

impl<T: Component> AnyComponent for T {
    fn build(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList) {
        Component::build(self, cx, c, dl);
    }
    fn fast_frame(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList) -> bool {
        Component::fast_frame(self, cx, c, dl)
    }
    fn root(&self) -> ItemId {
        Component::root(self)
    }
    fn destroy(&mut self, cx: &mut Cx) {
        Component::destroy(self, cx);
    }
    fn window_frame(&mut self, cx: &mut Cx, c: &Ctx, dl: &mut DrawList, root: ItemId) {
        Component::window_frame(self, cx, c, dl, root);
    }
    fn dispatch_with(&mut self, cx: &mut Cx, c: &Ctx, f: &mut dyn FnMut(&mut Cx, Dispatch<'_>)) {
        Component::dispatch_with(self, cx, c, f);
    }
    fn reflect(&self) -> Option<&dyn Reflect> {
        Component::reflect(self)
    }
    fn reflect_mut(&mut self) -> Option<&mut dyn Reflect> {
        Component::reflect_mut(self)
    }
}

/// One component: its name, the .dil it is in (as the build was given it), and how to
/// make one with nothing holding it.
#[derive(Clone, Copy)]
pub struct Entry {
    pub name: &'static str,
    pub file: &'static str,
    pub make: fn(&mut Cx) -> Box<dyn AnyComponent>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry").field("name", &self.name).field("file", &self.file).finish()
    }
}

/// What makes one of `T` for the table.
pub fn make<T: Component>(cx: &mut Cx) -> Box<dyn AnyComponent> {
    Box::new(T::new_root(cx))
}

/// A `global X reflect`: its properties by name.
#[derive(Clone, Copy)]
pub struct GlobalEntry {
    pub name: &'static str,
    pub props: &'static [PropInfo],
    pub get: fn(&Cx, &str) -> Option<Value>,
    pub set: fn(&mut Cx, &str, &Value) -> bool,
}

/// The entry a preview's argument names: a component by name, else by its file's name
/// (`main.dil`, `ui/main.dil` or `main`), the first in that file.
pub fn pick<'a>(table: &'a [Entry], what: &str) -> Option<&'a Entry> {
    if let Some(e) = table.iter().find(|e| e.name == what) {
        return Some(e);
    }
    let base = |p: &str| -> String {
        let leaf = p.rsplit(['/', '\\']).next().unwrap_or(p);
        leaf.strip_suffix(".dil").unwrap_or(leaf).to_string()
    };
    let want = base(what);
    table.iter().find(|e| base(e.file) == want)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &mut Cx) -> Box<dyn AnyComponent> {
        unreachable!()
    }

    #[test]
    fn picks_by_name_then_file() {
        let t = [Entry { name: "Main", file: "ui/main.dil", make: none }, Entry { name: "Card", file: "ui/card.dil", make: none }, Entry { name: "Row", file: "ui/card.dil", make: none }];
        assert_eq!(pick(&t, "Card").map(|e| e.name), Some("Card"));
        assert_eq!(pick(&t, "card.dil").map(|e| e.name), Some("Card"));
        assert_eq!(pick(&t, "ui\\main.dil").map(|e| e.name), Some("Main"));
        assert_eq!(pick(&t, "main").map(|e| e.name), Some("Main"));
        assert!(pick(&t, "Nope").is_none());
    }
}
