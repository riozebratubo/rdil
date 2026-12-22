//! What a `MemberRef` names (dilc's `PropDecl*`, `FuncDecl*`, `CallbackDecl*`): the
//! declaration it points at, read or written through the File.
//!
//! A ref's owner says whose lists to look in; `list` picks one for an element (0
//! `block_props`, 1 `local_func_decls`, 2 `repeat_funcs`), and is 0 for the others, whose
//! props, funcs and signals are each asked for by the accessor's own kind.

use super::run::Sema;
use crate::ast::*;

pub fn prop_decl(f: &File, p: PropRef) -> &PropDecl {
    let i = p.index as usize;
    match p.owner {
        Owner::Comp(c) => &f.components[c.idx()].props[i],
        Owner::Global(g) => &f.globals[g.idx()].props[i],
        Owner::NativeElem(n) => &f.native_elements[n.idx()].props[i],
        Owner::Elem(e) => &f.elem(e).block_props[i],
        Owner::BuiltinSignal => panic!("a built-in signal is no property"),
    }
}

pub fn prop_decl_mut(f: &mut File, p: PropRef) -> &mut PropDecl {
    let i = p.index as usize;
    match p.owner {
        Owner::Comp(c) => &mut f.components[c.idx()].props[i],
        Owner::Global(g) => &mut f.globals[g.idx()].props[i],
        Owner::NativeElem(n) => &mut f.native_elements[n.idx()].props[i],
        Owner::Elem(e) => &mut f.elem_mut(e).block_props[i],
        Owner::BuiltinSignal => panic!("a built-in signal is no property"),
    }
}

pub fn func_decl(f: &File, r: FuncRef) -> &FuncDecl {
    let i = r.index as usize;
    match r.owner {
        Owner::Comp(c) => &f.components[c.idx()].funcs[i],
        Owner::Global(g) => &f.globals[g.idx()].funcs[i],
        Owner::NativeElem(n) => &f.native_elements[n.idx()].funcs[i],
        Owner::Elem(e) => {
            let el = f.elem(e);
            if r.list == 2 { &el.repeat_funcs[i] } else { &el.local_func_decls[i] }
        }
        Owner::BuiltinSignal => panic!("a built-in signal is no function"),
    }
}

pub fn func_decl_mut(f: &mut File, r: FuncRef) -> &mut FuncDecl {
    let i = r.index as usize;
    match r.owner {
        Owner::Comp(c) => &mut f.components[c.idx()].funcs[i],
        Owner::Global(g) => &mut f.globals[g.idx()].funcs[i],
        Owner::NativeElem(n) => &mut f.native_elements[n.idx()].funcs[i],
        Owner::Elem(e) => {
            let el = f.elem_mut(e);
            if r.list == 2 { &mut el.repeat_funcs[i] } else { &mut el.local_func_decls[i] }
        }
        Owner::BuiltinSignal => panic!("a built-in signal is no function"),
    }
}

pub fn callback_decl(f: &File, r: CallbackRef) -> &CallbackDecl {
    let i = r.index as usize;
    match r.owner {
        Owner::Comp(c) => &f.components[c.idx()].callbacks[i],
        Owner::Global(g) => &f.globals[g.idx()].signals[i],
        Owner::NativeElem(n) => &f.native_elements[n.idx()].signals[i],
        Owner::Elem(_) => panic!("an element declares no signals"),
        Owner::BuiltinSignal => super::element_tables::builtin_signal_at(r.index),
    }
}

pub fn comp_prop(c: CompId, i: usize) -> PropRef {
    MemberRef { owner: Owner::Comp(c), list: 0, index: i as u32 }
}

pub fn comp_func(c: CompId, i: usize) -> FuncRef {
    MemberRef { owner: Owner::Comp(c), list: 0, index: i as u32 }
}

pub fn block_prop(e: ElemId, i: usize) -> PropRef {
    MemberRef { owner: Owner::Elem(e), list: 0, index: i as u32 }
}

impl Sema<'_> {
    pub fn prop_decl<'f>(&self, f: &'f File, p: PropRef) -> &'f PropDecl {
        prop_decl(f, p)
    }
    pub fn func_decl<'f>(&self, f: &'f File, r: FuncRef) -> &'f FuncDecl {
        func_decl(f, r)
    }
    pub fn func_decl_mut<'f>(&self, f: &'f mut File, r: FuncRef) -> &'f mut FuncDecl {
        func_decl_mut(f, r)
    }
}
