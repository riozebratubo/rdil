//! Functions of native elements and objects (dil_sema.cpp 5940..6038): native_func(),
//! native_method(), native_pointer_method().

use super::did_you_mean::did_you_mean;
use super::element_tables::{NativeKind, native_kind};
use super::elements::element_name;
use super::env::Env;
use super::read_element::in_binding;
use super::run::Sema;
use crate::ast::*;

/// A native object's function by name, from its declaration or a base's: the declaration
/// it is in, and its index there. `names` collects every name looked at, for did-you-mean.
fn native_func<'n>(n: &'n NativeKind, name: &str, names: &mut Vec<String>) -> Option<(&'n NativeElementDecl, usize)> {
    let decls: Vec<&NativeElementDecl> = if n.chain.is_empty() { vec![&n.decl] } else { n.chain.iter().collect() };
    for d in decls {
        for (i, func) in d.funcs.iter().enumerate() {
            if func.name == name {
                return Some((d, i));
            }
            names.push(func.name.clone());
        }
    }
    None
}

/// The File's own declaration of a native element by name, as a FuncRef's owner names it.
fn native_func_ref(f: &File, d: &NativeElementDecl, i: usize) -> Option<FuncRef> {
    let at = f.native_elements.iter().position(|x| x.name == d.name)?;
    Some(MemberRef { owner: Owner::NativeElem(NativeElemId(at as u32)), list: 0, index: i as u32 })
}

impl Sema<'_> {
    /// `graph.saveToImage(path)`: a function the native element declares, which its class
    /// defines.
    pub fn native_method(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        let kind = f.elem(on).kind.clone();
        let n = native_kind(&kind).expect("a native element's kind");
        let mut names = Vec::new();
        let found = native_func(n, &e.text, &mut names);
        let who = element_name(f.elem(on));
        // update(): every native element's, as it is every
        // PaintedItem's -- a repaint.
        if found.is_none() && e.text == "update" && e.a.is_empty() && !n.decl.object {
            if in_binding(env) {
                self.d.error(e.loc, "a binding cannot call 'update'; call it from a handler");
            }
            e.callee = Callee::ElementMethod;
            e.ref_elem = Some(on);
            e.ref_what = b'N';
            self.wrote(env, &format!("calls '{who}.update()'"));
            e.ty = Type::of(TypeKind::Void);
            return e.ty.clone();
        }
        let Some((d, i)) = found else {
            self.d.error(e.loc, format!("native element {kind} declares no function '{}'{}", e.text, did_you_mean(&e.text, &names)));
            self.check_args(f, e, env, None);
            e.ty = Type::default();
            return e.ty.clone();
        };
        let fd = &d.funcs[i];
        e.callee = Callee::ElementMethod;
        e.ref_elem = Some(on);
        e.ref_what = b'N';
        self.check_args(f, e, env, Some(&fd.params));
        let object = n.decl.object;
        if in_binding(env) && !(object && fd.has_reads) {
            let (what, how) = if object { ("object ", "; call it from a handler, or declare it `reads()`") } else { ("element ", "; call it from a handler") };
            self.d.error(e.loc, format!("a binding cannot call '{}', a function of native {what}{kind}{how}", e.text));
        } else if in_binding(env) {
            // `reads()`: a binding may call it; it depends on its arguments alone
        } else if !(object && fd.has_reads) {
            self.wrote(env, &format!("calls '{who}.{}()'", e.text));
        }
        e.ty = fd.ret.clone();
        e.ty.clone()
    }

    /// A function of a `native object`, called through a pointer of its type: a property, a
    /// parameter, anything that is one. Null calls nothing and answers the return type's
    /// zero. A `native type` has no functions DIL can call.
    pub fn native_pointer_method(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, lt: &Type) -> Type {
        let n = lt.nt.and_then(|nt| native_kind(&f.native_types[nt.idx()].name)).filter(|n| n.decl.object);
        let Some(n) = n else {
            self.d.error(
                e.loc,
                format!(
                    "'{}' is a native type, which DIL carries without calling into; declare it a `native object` with its functions, or give a global a function that takes it",
                    lt.name
                ),
            );
            self.check_args(f, e, env, None);
            e.ty = Type::default();
            return e.ty.clone();
        };
        let mut names = Vec::new();
        let Some((d, i)) = native_func(n, &e.text, &mut names) else {
            self.d.error(e.loc, format!("native object {} declares no function '{}'{}", n.decl.name, e.text, did_you_mean(&e.text, &names)));
            self.check_args(f, e, env, None);
            e.ty = Type::default();
            return e.ty.clone();
        };
        let fd = &d.funcs[i];
        e.callee = Callee::NativeMethod;
        e.func = native_func_ref(f, d, i);
        self.check_args(f, e, env, Some(&fd.params));
        if in_binding(env) && !fd.has_reads {
            self.d.error(e.loc, format!("a binding cannot call '{}', a function of native object {}; call it from a handler, or declare it `reads()`", e.text, n.decl.name));
        } else if !in_binding(env) && !fd.has_reads {
            self.wrote(env, &format!("calls '{}()' on a {}", e.text, n.decl.name));
        }
        e.ty = fd.ret.clone();
        e.ty.clone()
    }
}
