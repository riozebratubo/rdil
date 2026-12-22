# R9 (runtime-windows' created_while_running): a component whose root is in the overlay
# (a Window, a Popup) created into a container is not one of its children, only written
# there -- DIL's Instance::dil_in_overlay_ / put_in / take_out. rdil put it in the list.
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'


def patch(path, pairs):
    p = f'{root}/{path}'
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (path, old[:80])
        s = s.replace(old, new, 1)
    open(p, 'w', encoding='utf-8').write(s)


patch('crates/rdil-ui/src/created.rs', [
    ('''    /// Component.onDestruction
    fn dil_destroyed(&mut self, cx: &mut Cx, c: &Ctx);
}''', '''    /// Component.onDestruction
    fn dil_destroyed(&mut self, cx: &mut Cx, c: &Ctx);
    /// Its root is in the overlay (a Window, a Popup): created into a container it is not
    /// one of the container's children, only written there (DIL's dil_in_overlay_).
    fn dil_in_overlay(&self) -> bool {
        false
    }
}'''),
    ('''        let root = h.read(cx)?.dil_root();
        let driven: Rc<dyn Driven> = Rc::new(h);
        let owner = self.own_id(cx);
        cx.tree.rooted.insert(root, Rooted { handle: Box::new(h), dying: false, owner, driven: driven.clone() });
        self.items.push(Entry { driven, root, container, told: false });
        self.put_in(&mut cx.tree, root, container, index);''', '''        let (root, overlay) = h.read(cx).map(|k| (k.dil_root(), k.dil_in_overlay()))?;
        let driven: Rc<dyn Driven> = Rc::new(h);
        let owner = self.own_id(cx);
        cx.tree.rooted.insert(root, Rooted { handle: Box::new(h), dying: false, owner, driven: driven.clone() });
        self.items.push(Entry { driven, root, container, told: false });
        if overlay {
            // in no child list: the container neither places nor paints it, and only
            // remembers being written there
            cx.tree.set_overlay_parent(root, Some(container));
            self.bump(container);
        } else {
            self.put_in(&mut cx.tree, root, container, index);
        }'''),
])

patch('rdilc/src/emit/handles.rs', [
    ('''        let me = self.f.components.iter().find(|c| c.name == name).and_then(|c| c.root);
        if let Some(root) = me {
            self.teardown(self.el(root), &mut gone);
        }''', '''        let me = self.f.components.iter().find(|c| c.name == name).and_then(|c| c.root);
        if let Some(root) = me {
            self.teardown(self.el(root), &mut gone);
        }
        // a root in the overlay (a Window, a Popup): created into a container, it is not
        // one of its children (DIL's dil_in_overlay_)
        let overlay = if me.is_some_and(|r| self.el(r).overlay) { "\\n    fn dil_in_overlay(&self) -> bool {\\n        true\\n    }" } else { "" };'''),
    ('''    fn dil_fire(&mut self, cx: &mut Cx, c: &Ctx, f: Fire, args: &mut Args) -> bool {{\\n        self.dispatch(cx, c, f, args, &mut NoUp)\\n    }}\\n}}"
        );''', '''    fn dil_fire(&mut self, cx: &mut Cx, c: &Ctx, f: Fire, args: &mut Args) -> bool {{\\n        self.dispatch(cx, c, f, args, &mut NoUp)\\n    }}{overlay}\\n}}"
        );'''),
])
