//! Request (dil_sema.cpp 17048..17228): `Request { request: "person"; Number: "1224" }`
//! names one of the blocks in the .req files this compile was given (`--requests`), and sets
//! that block's fields as if they were properties. The id, the field names and their types,
//! and whether the block can be sent are all checked here, where it is written.

use super::did_you_mean::did_you_mean;
use super::element_tables::find_spec;
use super::env::Env;
use super::run::Sema;
use crate::ast::*;
use crate::req::ast::{ReqBlock, ReqType};
use crate::req::sema::{req_field_by_setter, req_field_names, req_result_reads};

/// The DIL type a declared field takes. A `file` field's value is a path, a string.
fn req_field_type(t: ReqType) -> Type {
    match t {
        ReqType::Int => Type::of(TypeKind::Int),
        ReqType::Real => Type::of(TypeKind::Real),
        ReqType::Bool => Type::of(TypeKind::Bool),
        ReqType::StringList => Type::list_of(Type::of(TypeKind::String)),
        ReqType::String | ReqType::File => Type::of(TypeKind::String),
    }
}

impl Sema<'_> {
    /// The block a Request element resolved to.
    fn req_block(&self, f: &File, on: ElemId) -> Option<&ReqBlock> {
        let id = f.elem(on).req?;
        Some(self.opt.requests.as_ref()?.entries[id.idx()].block())
    }

    /// `request: "person"`, read before anything else on the element: the rest of its
    /// properties are that request's fields. The assignment itself is taken out of the list
    /// once read, so nothing downstream looks for a property by that name.
    pub fn request_shape(&mut self, f: &mut File, e: ElemId) {
        if let Some(&c0) = f.elem(e).children.first() {
            self.d.error(f.elem(c0).loc, "a Request holds no elements");
        }
        let Some(at) = f.elem(e).props.iter().rposition(|p| p.name == "request") else {
            self.d.error(f.elem(e).loc, "a Request needs 'request:', the id of a request declared in a .req");
            return;
        };
        let a = f.elem_mut(e).props.remove(at);
        let loc = a.loc;
        let id = match a.value.as_deref() {
            Some(v) if v.kind == ExprKind::StringLit => v.text.clone(),
            _ => {
                self.d.error(loc, "'request' is the id of a declared request, written out: request: \"person\"");
                return;
            }
        };
        let Some(cat) = self.opt.requests.clone().filter(|c| !c.is_empty()) else {
            self.d.error(loc, format!("this screen is compiled against no .req file, so there is no request '{id}'; name the file in `requests` in build.rs (DIL's REQUESTS)"));
            return;
        };
        let Some(ei) = cat.find(&id) else {
            self.d.error(loc, format!("no request has the id '{id}'{}", did_you_mean(&id, &cat.ids())));
            return;
        };
        f.elem_mut(e).req = Some(ReqEntryId(ei as u32));

        // A block with no url has no send() to call: it is reusable, but it is not a
        // request anything can make.
        let b = cat.entries[ei].block();
        if !b.url.set {
            self.d.error(loc, format!("'{id}' declares no url, so there is nothing to send; it is a block for other requests to `use`"));
        }
        // A field with no default and no `: null` has to be given a value: the send would
        // fail with MissingField, and from DIL there is no other place to set it.
        for fd in &b.fields {
            if fd.has_default || fd.omit {
                continue;
            }
            if !f.elem(e).props.iter().any(|p| p.name == fd.setter) {
                self.d.error(loc, format!("'{id}' declares '{}' with no default, so it has to be given one here: {}: ...", fd.wire, fd.setter));
            }
        }
    }

    /// Whether `send()` on this element compiles: it does not if the id was never resolved,
    /// or the block it named declares no url.
    pub fn sendable(&self, f: &File, on: ElemId) -> bool {
        self.req_block(f, on).is_some_and(|b| b.url.set)
    }

    /// `result.age`, in a handler on a Request: the payload the `result` clause named.
    pub fn request_result(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        let _ = env; // nothing here is recorded: a result is read in a handler
        let Some(b) = self.req_block(f, on) else {
            // the id never resolved; already reported
            e.ty = Type::of(TypeKind::Unknown);
            return e.ty.clone();
        };
        let reads = req_result_reads(b);
        if let Some(r) = reads.iter().find(|r| r.name == e.text) {
            e.r#ref = Ref::ReqResult;
            e.ref_elem = Some(on);
            e.a.clear(); // the base named nothing of its own
            e.ty = req_field_type(r.ty);
            return e.ty.clone();
        }
        let msg = if reads.is_empty() {
            if b.result == crate::req::ast::ReqResult::None {
                format!("request '{}' declares no result, so there is nothing to read", b.id)
            } else {
                format!("request '{}'s result is one DIL cannot see into; read it from C++, or map it into a model the screen shows", b.id)
            }
        } else {
            let names: Vec<String> = reads.iter().map(|r| r.name.clone()).collect();
            format!("request '{}'s result has no '{}'{}", b.id, e.text, did_you_mean(&e.text, &names))
        };
        self.d.error(e.loc, msg);
        e.ty = Type::of(TypeKind::Unknown);
        e.ty.clone()
    }

    /// One of the fields the .req declared, written like a property. The name a .dil writes
    /// is the setter's, so that is what is matched.
    pub fn request_assignment(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize) -> bool {
        let ent = f.elem(e).req.expect("a resolved Request").idx();
        let cat = self.opt.requests.clone().expect("a catalog");
        let b = cat.entries[ent].block();
        let (name, aloc) = (f.elem(e).props[k].name.clone(), f.elem(e).props[k].loc);
        let Some(fi) = req_field_by_setter(b, &name).map(|x| b.fields.iter().position(|y| std::ptr::eq(x, y)).expect("in the block")) else {
            if find_spec("Request", &name).is_some() {
                self.d.error(aloc, format!("'{name}' is what a Request reports; it cannot be given a value"));
            } else {
                self.d.error(aloc, format!("request '{}' has no field '{name}'{}", b.id, did_you_mean(&name, &req_field_names(b))));
            }
            return false;
        };
        let a = &mut f.elem_mut(e).props[k];
        a.req_field = Some(CatalogField { entry: ent as u32, index: fi as u32 });
        a.geometry = false;
        let want = req_field_type(b.fields[fi].ty);

        let sink = self.scratch.sink();
        let mut env = Env { comp: Some(c), info: true, elem: Some(e), slot: Some(sink), ..Env::default() };
        let mut v = f.elem_mut(e).props[k].value.take().expect("an assignment has a value");
        let got = self.check_assign(f, &mut v, &mut env, &want);
        self.require_assignable(f, &got, &want, v.loc, &format!("'{name}'"));
        self.reject_percent(&v);
        f.elem_mut(e).props[k].value = Some(v);
        let tmp = self.scratch.take_sink(sink);
        self.add_slot(e, k, f, tmp);
        true
    }
}
