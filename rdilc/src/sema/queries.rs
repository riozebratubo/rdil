//! Query (dil_sema.cpp 17230..17496): `Query { query: "recentPosts"; userId: 7 }` names a
//! runnable block of the .qry files this compile was given (`--queries`) and sets that
//! block's properties as if they were the element's -- the same arrangement as a Request,
//! checked in the same places: the id, the property names and types, whether DIL can run
//! the block at all.

use super::did_you_mean::did_you_mean;
use super::element_tables::find_spec;
use super::env::Env;
use super::run::Sema;
use crate::ast::*;
use crate::qry::ast::{QReturns, QType, QryProp, QryQuery};
use crate::qry::catalog::{qry_element_runnable, qry_prop_settable, qry_result_reads};
use crate::qry::expr::qtype_name;

fn qry_prop_type(p: &QryProp) -> Type {
    match p.ty.kind {
        QType::Int => Type::of(TypeKind::Int),
        QType::Real => Type::of(TypeKind::Real),
        QType::Bool => Type::of(TypeKind::Bool),
        QType::StringList => Type::list_of(Type::of(TypeKind::String)),
        QType::IntList => Type::list_of(Type::of(TypeKind::Int)),
        QType::RealList => Type::list_of(Type::of(TypeKind::Real)),
        QType::String | QType::Enum => Type::of(TypeKind::String), // an enum: its value's name
    }
}

fn qry_read_type(t: QType) -> Type {
    match t {
        QType::Int => Type::of(TypeKind::Int),
        QType::Real => Type::of(TypeKind::Real),
        QType::Bool => Type::of(TypeKind::Bool),
        _ => Type::of(TypeKind::String),
    }
}

/// The first property of that name.
fn qry_prop_named(q: &QryQuery, name: &str) -> Option<usize> {
    q.props.iter().position(|p| p.name == name)
}

fn qry_prop_names(q: &QryQuery) -> Vec<String> {
    q.props.iter().map(|p| p.name.clone()).collect()
}

impl Sema<'_> {
    /// `query: "recentPosts"`, read before anything else on the element; taken out of the
    /// list once read. An id that does not resolve, or a block DIL cannot run, is said here
    /// and leaves the element's query empty.
    pub fn query_shape(&mut self, f: &mut File, e: ElemId) {
        if let Some(&c0) = f.elem(e).children.first() {
            self.d.error(f.elem(c0).loc, "a Query holds no elements");
        }
        let Some(at) = f.elem(e).props.iter().rposition(|p| p.name == "query") else {
            self.d.error(f.elem(e).loc, "a Query needs 'query:', the id of a query declared in a .qry");
            return;
        };
        let a = f.elem_mut(e).props.remove(at);
        let loc = a.loc;
        let id = match a.value.as_deref() {
            Some(v) if v.kind == ExprKind::StringLit => v.text.clone(),
            _ => {
                self.d.error(loc, "'query' is the id of a declared query, written out: query: \"recentPosts\"");
                return;
            }
        };
        let Some(cat) = self.opt.queries.clone().filter(|c| !c.is_empty()) else {
            self.d.error(loc, format!("this screen is compiled against no .qry file, so there is no query '{id}'; name the file in `queries` in build.rs (DIL's QUERIES)"));
            return;
        };
        let Some(ei) = cat.find(&id) else {
            self.d.error(loc, format!("no query has the id '{id}'{}", did_you_mean(&id, &cat.ids())));
            return;
        };
        let q = cat.entries[ei].q();
        if let Err(why) = qry_element_runnable(q) {
            self.d.error(loc, format!("'{id}': {why}"));
            return;
        }
        // A property with no default and no `: null` has to be given a value; one DIL
        // cannot give is refused for the same reason.
        let mut ok = true;
        for p in &q.props {
            if p.has_default || p.omit {
                continue;
            }
            if !qry_prop_settable(p) {
                self.d.error(
                    loc,
                    format!("'{id}' has the property '{}' with no default, of a type ({}) that DIL cannot give; run it from C++, or give the property a default", p.name, qtype_name(p.ty.kind)),
                );
                ok = false;
                continue;
            }
            if !f.elem(e).props.iter().any(|a| a.name == p.name) {
                self.d.error(loc, format!("'{id}' declares '{}' with no default, so it has to be given one here: {}: ...", p.name, p.name));
                ok = false;
            }
        }
        if ok {
            f.elem_mut(e).qry = Some(QryEntryId(ei as u32));
        }
    }

    /// `result.value`, `result.found`, `result.<member>`, in a handler on a Query.
    pub fn query_result(&mut self, f: &mut File, e: &mut Expr, on: ElemId, env: &mut Env) -> Type {
        let _ = env; // nothing here is recorded: a result is read in a handler
        let (Some(id), Some(cat)) = (f.elem(on).qry, self.opt.queries.clone()) else {
            // the id never resolved; already reported
            e.ty = Type::of(TypeKind::Unknown);
            return e.ty.clone();
        };
        let q = cat.entries[id.idx()].q();
        let reads = qry_result_reads(q);
        if let Some(r) = reads.iter().find(|r| r.name == e.text) {
            e.r#ref = Ref::QryResult;
            e.ref_elem = Some(on);
            e.a.clear(); // the base named nothing of its own
            e.ty = qry_read_type(r.ty);
            return e.ty.clone();
        }
        let ret = if q.returns.set { QReturns::from_i32(q.returns.v) } else { QReturns::None };
        let msg = if ret == QReturns::Values || ret == QReturns::Pairs {
            // The values are C++ only.
            let what = if ret == QReturns::Values { "a list of values (`returns: list T`)" } else { "a map (`returns: map K -> V`)" };
            format!("query '{}' returns {what}, which only C++ reads: a Query has no result.{} for it (its rowCount says how many rows came back)", q.final_id, e.text)
        } else if reads.is_empty() {
            let rows = q.mapping.rows;
            if rows && q.mapping.shape != QReturns::One {
                format!("query '{}' returns a list, which a screen reads through a model: add `into model \"...\"` to it, or read it from C++", q.final_id)
            } else if rows {
                format!(
                    "query '{}' returns rows of the app's own class, whose members DIL cannot see; read it from C++, or leave out `entity:` so dilc writes the row",
                    q.final_id
                )
            } else {
                format!("query '{}' declares no result, so there is nothing to read", q.final_id)
            }
        } else {
            let names: Vec<String> = reads.iter().map(|r| r.name.clone()).collect();
            let tail = if q.mapping.rows && !q.mapping.generated {
                " (the row is the app's own class, whose members DIL cannot see; read it from C++, or leave out `entity:` so dilc writes the row)"
            } else {
                ""
            };
            format!("query '{}'s result has no '{}'{}{tail}", q.final_id, e.text, did_you_mean(&e.text, &names))
        };
        self.d.error(e.loc, msg);
        e.ty = Type::of(TypeKind::Unknown);
        e.ty.clone()
    }

    /// One of the properties the .qry declared, written like a property of the element and
    /// set through the typed setter on the query object beside it.
    pub fn query_assignment(&mut self, f: &mut File, c: CompId, e: ElemId, k: usize) -> bool {
        let ent = f.elem(e).qry.expect("a resolved Query").idx();
        let cat = self.opt.queries.clone().expect("a catalog");
        let q = cat.entries[ent].q();
        let (name, aloc) = (f.elem(e).props[k].name.clone(), f.elem(e).props[k].loc);
        let Some(pi) = qry_prop_named(q, &name) else {
            if find_spec("Query", &name).is_some() {
                self.d.error(aloc, format!("'{name}' is what a Query reports; it cannot be given a value"));
            } else {
                self.d.error(aloc, format!("query '{}' has no property '{name}'{}", q.final_id, did_you_mean(&name, &qry_prop_names(q))));
            }
            return false;
        };
        let p = &q.props[pi];
        if !qry_prop_settable(p) {
            self.d.error(aloc, format!("'{name}' is of a type ({}) that DIL cannot give; run the query from C++ to set it", qtype_name(p.ty.kind)));
            return false;
        }
        {
            let a = &mut f.elem_mut(e).props[k];
            a.qry_prop = Some(CatalogField { entry: ent as u32, index: pi as u32 });
            a.geometry = false;
        }
        let want = qry_prop_type(p);
        if p.ty.kind == QType::Enum
            && let Some(v) = f.elem(e).props[k].value.as_deref()
            && (v.kind == ExprKind::Number || v.kind == ExprKind::BoolLit)
        {
            self.d.error(v.loc, format!("'{name}' is the .qry enum {}, given by its value's name, as in {name}: \"{}Value\"", p.ty.en, p.ty.en));
            return false;
        }
        let sink = self.scratch.sink();
        let mut env = Env { comp: Some(c), info: true, elem: Some(e), slot: Some(sink), ..Env::default() };
        let mut v = f.elem_mut(e).props[k].value.take().expect("an assignment has a value");
        let got = self.check_assign(f, &mut v, &mut env, &want);
        self.require_assignable(f, &got, &want, v.loc, &format!("'{name}'"));
        self.reject_percent(&v);
        // An enum is given by its value's name: a literal one is checked here, anything
        // else when it runs (Failure::BadField).
        if p.ty.kind == QType::Enum && v.kind == ExprKind::StringLit {
            let en = cat.files.iter().flat_map(|f| f.enums.iter()).rfind(|x| x.name == p.ty.en);
            if let Some(en) = en
                && !en.values.iter().any(|x| x.name == v.text)
            {
                let names: Vec<String> = en.values.iter().map(|x| x.name.clone()).collect();
                self.d.error(v.loc, format!("'{}' is not a value of {}{}", v.text, en.name, did_you_mean(&v.text, &names)));
            }
        }
        f.elem_mut(e).props[k].value = Some(v);
        let tmp = self.scratch.take_sink(sink);
        self.add_slot(e, k, f, tmp);
        true
    }
}
