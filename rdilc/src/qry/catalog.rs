//! What a .dil's `Query` element reads of a block (dil_qry_emit.cpp 1742..1885): the
//! class's C++ name, the result's reads, whether DIL can run it, which properties DIL can
//! give.

use super::ast::*;
use super::parser::qreturns_is_scalar;

impl QryCatalogEntry {
    /// The class, as C++ spells it from outside: "qry::Store::AllNotes".
    pub fn cxx(&self) -> String {
        let q = self.q();
        let group = if q.group.is_empty() { String::new() } else { format!("{}::", q.group) };
        format!("{}::{group}{}", self.ns, q.name)
    }
}

/// What a .dil can read of a Query's answer, after `result.`.
pub fn qry_result_reads(q: &QryQuery) -> Vec<QryResultRead> {
    let mut v = Vec::new();
    let ret = if q.returns.set { QReturns::from_i32(q.returns.v) } else { QReturns::None };
    let add = |v: &mut Vec<QryResultRead>, name: &str, kind: QryResultReadKind, ty: QType, member: &str| {
        v.push(QryResultRead { name: name.into(), kind, ty, member: member.into(), ..QryResultRead::default() });
    };
    if q.mapping.rows {
        if q.mapping.shape != QReturns::One {
            return v; // a list is read through a model, or from C++
        }
        add(&mut v, "found", QryResultReadKind::Found, QType::Bool, "row");
        v.last_mut().expect("just added").boxed = q.entity.set && q.entity_boxed;
        if !q.mapping.generated {
            return v; // the app's own class: its members are not dilc's to see
        }
        for g in &q.mapping.members {
            let ty = match g.ty {
                QColType::Int => QType::Int,
                QColType::Real => QType::Real,
                QColType::Bool => QType::Bool,
                QColType::String => QType::String,
                QColType::Bytes => continue, // DIL has no bytes
            };
            v.push(QryResultRead { name: g.name.clone(), kind: QryResultReadKind::Member, ty, member: g.name.clone(), optional: g.optional, boxed: false });
        }
        return v;
    }
    if qreturns_is_scalar(ret) {
        let t = match ret {
            QReturns::ScalarInt => QType::Int,
            QReturns::ScalarReal => QType::Real,
            QReturns::ScalarBool => QType::Bool,
            _ => QType::String,
        };
        add(&mut v, "value", QryResultReadKind::Value, t, "scalar");
        add(&mut v, "found", QryResultReadKind::Found, QType::Bool, "scalar");
        return v;
    }
    if ret == QReturns::Exists {
        add(&mut v, "exists", QryResultReadKind::Exists, QType::Bool, "exists");
    }
    v
}

/// Whether a `Query` can run this block from DIL, and if not, why not.
pub fn qry_element_runnable(q: &QryQuery) -> Result<(), String> {
    if !q.has_query || q.db.is_none() {
        return Err(format!("{} is a block other queries `use`: it has no query to run", q.name));
    }
    // A Database whose connection is the app's is run through the one the app handed over.
    if q.kind.set && q.instance.set {
        let what = if q.instance_many { "a list of objects" } else { "an object" };
        return Err(format!(
            "{} takes {what} of the app's own class, which a .dil cannot make; run it from Rust, or write it from properties (leave out `instance:`)",
            q.name
        ));
    }
    Ok(())
}

/// Whether DIL can give a property: every type it has (list<int>/list<real>
/// as DIL's lists; an enum by the value's name, as a string).
pub fn qry_prop_settable(_p: &QryProp) -> bool {
    true
}
