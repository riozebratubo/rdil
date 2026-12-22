//! An inline Component created while running (D46). The parser made it a block over
//! `0..0`: here its copies are rows the owner makes on demand, each placed in the container
//! it was created into and listed with the owner's other creations, so that `valid`,
//! `destroy()`, `count` and `children` are the same for it. One written inside a repeated
//! block keeps its rows in the copy around it.

use super::{Emitter, Ek};
use crate::ast::{Element, Expr, ExprKind, Type};
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// The block of an inline Component a handle type names, and the item each copy is.
    pub(super) fn inline_block(&self, t: &Type) -> Option<(&'a Element, &'a Element)> {
        let b = self.el(t.tmpl?);
        let root = self.el(*b.children.first()?);
        Some((b, root))
    }

    /// The row member naming the item each copy is: of a component, its root.
    fn row_item(&self, root: &Element) -> String {
        if root.instance_of.is_some() { format!("{}_root", self.var(root)) } else { self.var(root) }
    }

    /// `body` once for every list of the block's rows: loops over the copies around it,
    /// naming their indices as `vec_path` does.
    fn every_list(&self, b: &Element, body: &str) -> String {
        let mut around = Vec::new();
        let mut at = b.owning_repeat.map(|o| self.el(o));
        while let Some(o) = at {
            around.push(o);
            at = o.owning_repeat.map(|x| self.el(x));
        }
        around.iter().fold(body.to_string(), |inner, o| format!("for k{} in 0..{}.len() {{ {inner} }}", o.repeat_index, self.vec_path(o)))
    }

    /// `body` once for every copy of `b`, with its index and those around it named.
    pub(super) fn every_copy_of(&self, b: &Element, body: &str) -> String {
        self.every_list(b, &format!("for k{} in 0..{}.len() {{ {body} }}", b.repeat_index, self.vec_path(b)))
    }

    /// `h as note`: the same row, or none when it is of no such.
    pub(super) fn inline_cast(&self, t: &Type, h: &str) -> Option<String> {
        let (b, root) = self.inline_block(t)?;
        let look = self.every_list(b, &format!("if {}.iter().any(|r| Some(r.{}) == dil_h) {{ dil_out = dil_h; }}", self.vec_path(b), self.row_item(root)));
        Some(format!("{{ let dil_h = {h}; let mut dil_out = None; {look} dil_out }}"))
    }

    /// `note.create(notes, { body: "x" })`
    pub(super) fn inline_create(&self, e: &Expr) -> Option<String> {
        let (b, root) = self.inline_block(&e.ty)?;
        let Some(into) = e.ref_elem else { return Some(self.todo("creating an inline Component into nothing")) };
        let (n, k) = (b.repeat_index, Ek::default());
        let (vp, ka) = (self.vec_path(b), self.outer_args(b));
        let (mut lets, mut sets) = (String::new(), String::new());
        let mut next = 1;
        if let Some(lit) = e.a.get(1).filter(|a| a.kind == ExprKind::StructLit) {
            for (i, (v, field)) in lit.a.iter().zip(&lit.fields).enumerate() {
                let Some(p) = root.block_props.iter().find(|p| &p.name == field) else { return Some(self.todo("giving an inline Component a property it did not declare")) };
                let _ = write!(lets, "let dil_p{i} = {}; ", self.as_type(v, &p.ty, k));
                let _ = write!(sets, "{} ", self.row_write(b, p, &format!("dil_p{i}")));
            }
            next = 2;
        }
        let index = e.a.get(next).map_or("-1".to_string(), |a| format!("(({}) as i32)", self.ex(a, k)));
        // `stack.push(page, { })`, replace and pushImmediate: made into the stack's box, adopted
        // by the stack -- which destroys it once it is popped -- and handed to the control
        if e.ref_what != 0 {
            let stack = self.el(into);
            let call = self.stack_call(stack, e.ref_what);
            return Some(format!(
                "{{ {lets}let dil_stack = {}{}_root; match rdil_ui::nav::stack_box(cx, dil_stack) {{ None => None, Some(dil_box) => {{ self.rep{n}_new(cx{ka}, -1); let dil_k = {vp}.len() - 1; {sets}let dil_page = {vp}[dil_k].{}; self.dil_created.add_row(cx, dil_page, dil_box, -1); let dil_h = Some(dil_page); rdil_ui::nav::stack_adopt(cx, dil_stack, dil_page, dil_h); let _ = {call}; dil_h }} }} }}",
                self.scope_path(stack),
                self.var(stack),
                self.row_item(root)
            ));
        }
        // (nothing of it is computed until the frame does, as in DIL)
        Some(format!(
            "{{ {lets}let dil_at = {index}; self.rep{n}_new(cx{ka}, -1); let dil_k = {vp}.len() - 1; {sets}let dil_root = {vp}[dil_k].{}; let dil_into = {}; self.dil_created.add_row(cx, dil_root, dil_into, dil_at); Some(dil_root) }}",
            self.row_item(root),
            self.item(self.el(into))
        ))
    }

    /// Row `dil_k`'s property written: through its setter when something follows it.
    fn row_write(&self, b: &Element, p: &crate::ast::PropDecl, value: &str) -> String {
        let (n, f) = (b.repeat_index, self.prop_field(&p.name));
        if p.slot >= 0 {
            format!("self.rep{n}_set_{}({}dil_k, {value});", f.trim_start_matches("r#"), self.outer_first(b))
        } else {
            format!("{}[dil_k].{f} = {value};", self.vec_path(b))
        }
    }

    /// A property of the row a handle names: its default when it names none.
    pub(super) fn inline_read(&self, of: &Type, h: &str, name: &str) -> Option<String> {
        let (b, root) = self.inline_block(of)?;
        let Some(p) = root.block_props.iter().find(|p| p.name == name) else { return Some(self.todo("reading what an inline Component did not declare, through a handle")) };
        let (vp, v, f) = (self.vec_path(b), self.row_item(root), self.prop_field(&p.name));
        let look = self.every_list(b, &format!("if let Some(r) = {vp}.iter().find(|r| Some(r.{v}) == dil_h) {{ dil_out = Some(r.{f}.clone()); }}"));
        Some(format!("{{ let dil_h = {h}; let mut dil_out = None; {look} dil_out.unwrap_or_default() }}"))
    }

    /// The statement writing one.
    pub(super) fn inline_assign(&self, of: &Type, h: &str, name: &str, value: &str) -> Option<String> {
        let (b, root) = self.inline_block(of)?;
        let Some(p) = root.block_props.iter().find(|p| p.name == name) else { return Some(self.todo("writing what an inline Component did not declare, through a handle")) };
        let (vp, v) = (self.vec_path(b), self.row_item(root));
        let write = self.every_list(b, &format!("if let Some(dil_k) = {vp}.iter().position(|r| Some(r.{v}) == dil_h) {{ {} }}", self.row_write(b, p, "dil_v.clone()")));
        Some(format!("{{ let dil_v = {value}; let dil_h = {h}; {write} }}"))
    }

    /// What drops the rows destroy() marked, in the loop over what is on its way out.
    pub(super) fn inline_gone(&self, info: &super::Info) -> String {
        let mut out = String::new();
        for b in info.repeats.iter().map(|&b| self.el(b)).filter(|b| !b.creatable.is_empty()) {
            let (n, Some(&root)) = (b.repeat_index, b.children.first()) else { continue };
            let (vp, v) = (self.vec_path(b), self.row_item(self.el(root)));
            let drop = self.every_list(b, &format!("if let Some(dil_k) = {vp}.iter().position(|r| r.{v} == dil_root) {{ let dil_r = {vp}.remove(dil_k); Self::rep{n}_drop(cx, dil_r); }}"));
            let _ = writeln!(out, "            {drop}");
        }
        out
    }

    /// In the drop of a copy: the rows created into it go from the creator's list too.
    pub(super) fn inline_rows_gone(&self, x: &Element) -> String {
        let Some(&root) = x.children.first().filter(|_| !x.creatable.is_empty()) else { return String::new() };
        format!("        for dil_r in &r.rep{} {{\n            cx.tree.destroy_instance(Some(dil_r.{}));\n        }}\n", x.repeat_index, self.row_item(self.el(root)))
    }
}
