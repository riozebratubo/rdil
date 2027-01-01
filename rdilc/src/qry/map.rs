//! What a query's rows go into (dil_qry_map.cpp).
//!
//! A query that returns rows fills either the app's own class (`entity: native
//! "app::Post"`) or a struct dilc writes from the columns the statement returns. Which
//! column feeds which member is the `map` lines': `map natural` pairs a column with the
//! member of its name (`map natural camel`: of its camelCase name), and `map column ->
//! member` pairs one by hand, with `on null` and `via`. This pass turns the lines into a flat
//! list of rules, and lands each on the column it reads when the columns are known.

use super::ast::*;
use super::parser::{qreturns_is_rows, qreturns_is_scalar, qreturns_is_values, qreturns_name, qreturns_text};
use crate::cxx_names::why_reserved;
use crate::emit::is_rust_keyword;
use crate::diag::Diags;
use crate::sema::did_you_mean::did_you_mean;
use std::collections::{BTreeMap, BTreeSet};

fn lower_of(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn upper_of(s: &str) -> String {
    s.to_ascii_uppercase()
}

fn usable_member(s: &str) -> bool {
    qry_is_identifier(s) && why_reserved(s).is_none() && !is_rust_keyword(s)
}

/// What a literal is, in the words a message uses.
fn literal_kind_name(k: QType) -> &'static str {
    match k {
        QType::Int => "an int",
        QType::Real => "a real",
        QType::Bool => "a bool",
        QType::String => "a string",
        QType::Enum => "an enum value",
        _ => "a list",
    }
}

fn col_kind_name(t: QColType) -> &'static str {
    match t {
        QColType::Int => "an int",
        QColType::Real => "a real",
        QColType::Bool => "a bool",
        QColType::String => "a string",
        QColType::Bytes => "bytes",
    }
}

/// Whether an `on null` literal can stand in for a member of type `t` in a struct dilc
/// writes: the same kind, or a whole number for a real.
fn on_null_fits(lit: QType, t: QColType) -> bool {
    match t {
        QColType::Int => lit == QType::Int,
        QColType::Real => lit == QType::Real || lit == QType::Int,
        QColType::Bool => lit == QType::Bool,
        QColType::String => lit == QType::String,
        QColType::Bytes => false,
    }
}

/// `user_id` -> `userId` (leading underscores kept).
pub fn qry_camel(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() && b[i] == b'_' {
        out.push(b[i]);
        i += 1;
    }
    let (mut started, mut up) = (false, false);
    for &c in &b[i..] {
        if c == b'_' {
            up = started;
            continue;
        }
        out.push(if up { c.to_ascii_uppercase() } else { c });
        started = true;
        up = false;
    }
    String::from_utf8(out).expect("only ASCII changed")
}

/// The order the members of a row are set in.
pub fn qry_sets_before(a: &QryMapRuleOrder, b: &QryMapRuleOrder) -> bool {
    if a.natural != b.natural {
        return a.natural;
    }
    if a.natural {
        return a.column < b.column;
    }
    if a.order != b.order {
        return a.order < b.order;
    }
    a.column < b.column
}

pub fn qry_upper_camel(member: &str) -> String {
    let c = qry_camel(member);
    let c = c.trim_start_matches('_');
    let mut b = c.as_bytes().to_vec();
    if b.is_empty() {
        return "DilQryNone_".into();
    }
    b[0] = b[0].to_ascii_uppercase();
    String::from_utf8(b).expect("only ASCII changed")
}

pub fn qry_write_tokens(member: &str) -> String {
    format!("{member}, {}", qry_upper_camel(member))
}

/// The camelCase spelling with its first letter (past underscores) lower-cased.
fn lower_camel(member: &str) -> String {
    let mut b = qry_camel(member).into_bytes();
    if let Some(c) = b.iter_mut().find(|c| **c != b'_') {
        *c = c.to_ascii_lowercase();
    }
    String::from_utf8(b).expect("only ASCII changed")
}

pub fn qry_read_tokens(member: &str) -> String {
    let mut lower = lower_camel(member);
    if lower == member {
        lower = "dil_qry_none_".into(); // the member's own getter is already tried
    }
    format!("{member}, {}, {lower}", qry_upper_camel(member))
}

/// The accessors the C++ compiler tries for a member, for --dump-qry: the setters a read
/// fills it with (dil_qry_emit.cpp's setter_forms).
pub fn setter_forms(m: &str) -> String {
    format!("set_{m}() | set{}() | .{m}", qry_upper_camel(m))
}

/// ...and the getters a write reads (getter_forms).
pub fn getter_forms(m: &str) -> String {
    let lower = lower_camel(m);
    let up = qry_upper_camel(m);
    let mid = if lower != m { format!("{lower}() | ") } else { String::new() };
    format!("{m}() | {mid}is{up}() | get{up}() | .{m}")
}

/// The hits of a fixed mapping, in the order the members are set (dil_qry_emit.cpp's
/// set_order).
pub fn set_order(m: &Mapping) -> Vec<usize> {
    let key = |i: usize| {
        let r = &m.rules[m.hit_rules[i] as usize];
        QryMapRuleOrder { natural: r.natural, column: m.hit_at[i], order: r.order }
    };
    let mut order: Vec<usize> = (0..m.hit_rules.len()).collect();
    order.sort_by(|&a, &b| {
        if qry_sets_before(&key(a), &key(b)) {
            std::cmp::Ordering::Less
        } else if qry_sets_before(&key(b), &key(a)) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    order
}

/// The generated struct's member type, as C++.
pub fn qry_col_cxx(t: QColType) -> &'static str {
    match t {
        QColType::Int => "int64_t",
        QColType::Real => "double",
        QColType::Bool => "bool",
        QColType::String => "std::string",
        QColType::Bytes => "std::vector<uint8_t>",
    }
}

#[derive(Clone, Copy)]
struct Hit {
    rule: i32,
    column: i32,
}

/// What a query's rows go into. `known` is every column the schema knows of the tables the
/// query reads, which is what `map natural` has to have a name for.
pub fn qry_resolve_mapping(q: &mut QryQuery, ctx: &QryMapContext, d: &mut Diags) {
    q.mapping = Mapping::default();
    let ret = if q.returns.set { QReturns::from_i32(q.returns.v) } else { QReturns::None };

    // An `entity:` of the block's own says the query returns rows; a group's is a default.
    // A generated write that takes an `instance:` is a writer (dilc review 2026-10-19).
    let writer = q.kind.set && q.kind.v != QKind::Select as i32 && q.instance.set && !q.returning.set;
    let own_entity = q.entity.set && !q.entity_group_default && !writer;
    let implied = q.entity.set && !q.returns.set && !writer && (own_entity || (q.checked.ran && q.checked.has_columns && !q.checked.columns.is_empty()));
    let rows = qreturns_is_rows(ret) || implied;

    // `list T` / `map K -> V`.
    if qreturns_is_values(ret) {
        let what = format!(
            "`returns: {}` gives {}",
            qreturns_text(q),
            if ret == QReturns::Values { "the first column of each row" } else { "the first two columns of each row" }
        );
        if own_entity {
            d.error(q.entity.loc, format!("{}: `entity:` says what rows go into, and {what}, not rows; take the `entity:` out, or say `returns: list`", q.name));
        }
        if let Some(m0) = q.maps.first() {
            d.error(m0.loc, format!("{}: `map` says which column goes into which member, and {what} as values; take the `map` lines out", q.name));
        }
        if q.into_model.set {
            d.error(q.into_model.loc, format!("{}: `into model` takes rows, and {what}, which only Rust reads; say `returns: list` with an entity", q.name));
        }
        let need = if ret == QReturns::Values { 1 } else { 2 };
        let n = q.checked.columns.len();
        if q.checked.ran && q.checked.has_columns && n < need {
            let s = if n == 1 { "" } else { "s" };
            let tail = if n == 0 { " (an INSERT, UPDATE or DELETE has none unless it says RETURNING)" } else { "" };
            d.error(q.returns.loc, format!("{}: {what}, and its statement returns {n} column{s}{tail}", q.name));
        }
        // The emitted run() expects the one column count the build saw (dilc review pass 2,
        // 2026-10-18).
        if q.checked.ran && !q.checked.columns_agree {
            d.error(
                q.returns.loc,
                format!(
                    "{}: {what}, and the forms its {{{{ }}}} holes write return different columns ({}); the emitted run() expects one shape, so make the forms alike",
                    q.name, q.checked.columns_differ
                ),
            );
        }
        return;
    }
    // A scalar reads the first column by position, as values do (dilc review pass 2).
    if qreturns_is_scalar(ret) && q.checked.ran && !q.checked.columns_agree {
        d.error(
            q.returns.loc,
            format!(
                "{}: `returns: {}`, and the forms its {{{{ }}}} holes write return different columns ({}); the emitted run() expects one shape, so make the forms alike",
                q.name,
                qreturns_text(q),
                q.checked.columns_differ
            ),
        );
        return;
    }
    if own_entity && !rows {
        d.error(
            q.entity.loc,
            format!("`entity:` says what rows go into, and this query says `returns: {}`, which returns none; use `returns: list` or `returns: one`, or take the `entity:` out", qreturns_name(ret)),
        );
        return;
    }
    if !q.maps.is_empty() && !rows {
        d.error(q.maps[0].loc, "`map` says how the columns of a row go into an entity, and this query returns no rows: add `returns: list` or `returns: one`");
        return;
    }
    // `into model` puts the rows of a list into a model.
    if q.into_model.set && (!rows || (if qreturns_is_rows(ret) { ret } else { QReturns::List }) != QReturns::List) {
        let what = if rows { "returns one row (`returns: one`)".to_string() } else { format!("returns no rows (`returns: {}`)", qreturns_name(ret)) };
        d.error(q.into_model.loc, format!("{}: `into model` takes the rows of a list, and this query {what}; use `returns: list`", q.name));
        return;
    }
    if q.into_model.set && q.entity.set && q.entity_boxed {
        d.error(
            q.into_model.loc,
            format!("{}: `into model` copies each row into a model, and `boxed` rows are boxes, which it does not copy; take `boxed` off, or fill the model from Rust", q.name),
        );
        return;
    }
    if q.model_key.set && !q.into_model.set {
        d.error(q.model_key.loc, format!("{}: `key` belongs to an `into model` line", q.name));
    }
    if !rows {
        return;
    }

    let mut m = Mapping {
        rows: true,
        shape: if qreturns_is_rows(ret) { ret } else { QReturns::List },
        generated: !q.entity.set,
        entity: if q.entity.set { q.entity.v.clone() } else { "Row".into() },
        ..Mapping::default()
    };
    let at = if q.returns.set { q.returns.loc } else { q.entity.loc };
    let checked = q.checked.ran && q.checked.has_columns;
    let cols = &q.checked.columns;

    if q.checked.ran {
        if q.checked.has_columns && cols.is_empty() {
            d.error(at, format!("{} returns rows, and its statement returns no columns (an INSERT, UPDATE or DELETE has none unless it says RETURNING)", q.name));
            q.mapping = m;
            return;
        }
        if !q.checked.columns_agree {
            d.error(
                at,
                format!(
                    "{} returns rows, and the forms its {{{{ }}}} holes write return different columns ({}): a row payload has one shape. Make the forms alike, or say `unchecked` and map by name",
                    q.name, q.checked.columns_differ
                ),
            );
            q.mapping = m;
            return;
        }
    }
    if m.generated && !checked {
        d.error(
            at,
            format!(
                "{} returns rows into a struct dilc writes from the columns of its statement, and this query is not checked so dilc does not know them; name the app's own class with `entity: native \"app::Row\"`",
                q.name
            ),
        );
        q.mapping = m;
        return;
    }
    m.fixed = checked && !q.checked.has_star;

    // A compound SELECT: every column says its type (dilc review 2026-10-19, user's
    // decision).
    if checked && q.checked.compound {
        let mut said = false;
        for c in cols.iter().filter(|c| !c.has_suffix) {
            d.error(
                at,
                format!(
                    "{}: the column `{}` of a compound SELECT (UNION, EXCEPT or INTERSECT) has no type of its own -- SQLite reports the first SELECT's column, whatever the others hold -- so say it: `AS \"{}:int\"` (int, real, string, bool or bytes; add ? for one that may be NULL)",
                    q.name, c.name, c.name
                ),
            );
            said = true;
        }
        if said {
            q.mapping = m;
            return;
        }
    }

    // ---- the names a rule can start from ----
    let mut names: Vec<String> = Vec::new(); // spelled once, result columns first
    let mut have = BTreeSet::new();
    if checked {
        for c in cols {
            if have.insert(upper_of(&c.name)) {
                names.push(c.name.clone());
            }
        }
    }
    for n in ctx.known {
        if have.insert(upper_of(n)) {
            names.push(n.clone());
        }
    }
    let explicit_cols: BTreeSet<String> = q.maps.iter().filter(|mp| mp.kind == QryMapKind::Column).map(|mp| upper_of(&mp.column)).collect();
    let mut lines = q.maps.clone();
    if lines.is_empty() {
        lines.push(QryMap { kind: QryMapKind::Natural, loc: q.loc, ..QryMap::default() });
    }
    let mut bad = false;
    for (li, mp) in lines.iter().enumerate() {
        if mp.kind != QryMapKind::Column {
            for n in &names {
                if explicit_cols.contains(&upper_of(n)) {
                    continue;
                }
                let member = if mp.kind == QryMapKind::NaturalCamel { qry_camel(n) } else { n.clone() };
                if !usable_member(&member) {
                    continue;
                }
                m.rules.push(MapRule { column: lower_of(n), member, natural: true, order: li as i32, loc: mp.loc, ..MapRule::default() });
            }
            continue;
        }
        if !usable_member(&mp.member) {
            let why = if let Some(what) = why_reserved(&mp.member) {
                format!("it is {what}")
            } else if is_rust_keyword(&mp.member) {
                "it is a Rust keyword".to_string()
            } else {
                "it is not an identifier".to_string()
            };
            d.error(mp.loc, format!("`{}` cannot be a member's name: {why}", mp.member));
            bad = true;
            continue;
        }
        if m.fixed && !cols.iter().any(|c| upper_of(&c.name) == upper_of(&mp.column)) {
            let names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
            d.error(mp.loc, format!("`map {} -> {}`: the query returns no column called {}{}", mp.column, mp.member, mp.column, did_you_mean(&mp.column, &names)));
            bad = true;
            continue;
        }
        if mp.has_on_null && mp.on_null.kind == QType::Enum {
            let e = ctx.enums.and_then(|es| es.iter().rev().find(|x| x.name == mp.on_null_enum));
            let ok = e.is_some_and(|e| e.values.iter().any(|v| v.name == mp.on_null.text));
            if !ok {
                let why = if e.is_some() { format!("{} has no such value", mp.on_null_enum) } else { format!("there is no enum called {}", mp.on_null_enum) };
                d.error(mp.loc, format!("`on null {}.{}`: {why}", mp.on_null_enum, mp.on_null.text));
                bad = true;
                continue;
            }
        }
        if m.generated && !mp.via.is_empty() {
            d.error(
                mp.loc,
                "`via` converts into a member of the app's own class, and this query has no `entity:`, so dilc would have to guess the member's type; name the class with `entity: native \"...\"`",
            );
            bad = true;
            continue;
        }
        m.rules.push(MapRule {
            column: lower_of(&mp.column),
            member: mp.member.clone(),
            order: li as i32,
            has_on_null: mp.has_on_null,
            on_null: mp.on_null.clone(),
            on_null_enum: mp.on_null_enum.clone(),
            via: mp.via.clone(),
            loc: mp.loc,
            ..MapRule::default()
        });
    }
    if bad {
        q.mapping = m;
        return;
    }
    let mut member_ids: BTreeMap<String, i32> = BTreeMap::new();
    for (i, r) in m.rules.iter_mut().enumerate() {
        r.slot = i as i32;
        let n = member_ids.len() as i32;
        r.member_id = *member_ids.entry(r.member.clone()).or_insert(n);
    }

    // ---- against the columns the build knows ----
    let mut hits: Vec<Hit> = Vec::new();
    if checked {
        for (ci, c) in cols.iter().enumerate() {
            for (ri, r) in m.rules.iter().enumerate() {
                if r.column == lower_of(&c.name) {
                    hits.push(Hit { rule: ri as i32, column: ci as i32 });
                }
            }
        }
        // Two result columns with one name land on one rule: said, naming both (dilc
        // review pass 2, 2026-10-18).
        let mut said_twice = BTreeSet::new();
        for i in 0..hits.len() {
            for j in i + 1..hits.len() {
                let a = &m.rules[hits[i].rule as usize];
                let b = &m.rules[hits[j].rule as usize];
                if a.member_id != b.member_id || a.order != b.order || hits[i].column == hits[j].column || !said_twice.insert(a.member_id) {
                    continue;
                }
                d.warn(
                    at,
                    format!(
                        "{}: the statement returns a column called `{}` twice (column {} and column {}), and {} takes the last one; alias one of them (`AS other_name`) if both are wanted",
                        q.name,
                        cols[hits[i].column as usize].name,
                        hits[i].column + 1,
                        hits[j].column + 1,
                        a.member
                    ),
                );
            }
        }
        let kept: Vec<Hit> = (0..hits.len())
            .filter(|&i| {
                let a = &m.rules[hits[i].rule as usize];
                !(0..hits.len()).any(|j| {
                    let b = &m.rules[hits[j].rule as usize];
                    j != i && b.member_id == a.member_id && (b.order > a.order || (b.order == a.order && hits[j].column > hits[i].column))
                })
            })
            .map(|i| hits[i])
            .collect();
        hits = kept;
    }
    for h in &hits {
        m.hit_rules.push(h.rule);
        m.hit_at.push(h.column);
    }

    // ---- a struct dilc writes ----
    if m.generated {
        let mut seen = BTreeSet::new();
        let mut refused = false;
        // A column that is to be a member and has no name a member can have.
        let any_natural = q.maps.is_empty() || q.maps.iter().any(|mp| mp.kind != QryMapKind::Column);
        if any_natural {
            for c in cols {
                if usable_member(&c.name) || explicit_cols.contains(&upper_of(&c.name)) {
                    continue;
                }
                let why = if let Some(what) = why_reserved(&c.name) {
                    format!("it is {what}")
                } else if is_rust_keyword(&c.name) {
                    "it is a Rust keyword".to_string()
                } else {
                    "it is not an identifier".to_string()
                };
                d.error(
                    at,
                    format!(
                        "{}: the column `{}` cannot be a member of the struct dilc writes: {why}. Give it an alias that says its type: `AS \"name:int\"` (int, real, string, bool or bytes; add ? for one that may be NULL), or map it with a `map` line",
                        q.name, c.raw
                    ),
                );
                refused = true;
            }
        }
        for h in &hits {
            let r = &m.rules[h.rule as usize];
            let c = &cols[h.column as usize];
            if !c.type_known {
                d.error(
                    at,
                    format!(
                        "{}: the type of the column `{}` is not known -- it is not a plain column of a table with a type -- so dilc cannot write a member for it. Say it in the query: `AS \"{}:int\"` (int, real, string, bool or bytes; add ? for one that may be NULL), or use `entity: native`",
                        q.name, c.name, c.name
                    ),
                );
                refused = true;
                continue;
            }
            // `on null` into the member dilc writes (dilc review 2026-10-19).
            if r.has_on_null && !on_null_fits(r.on_null.kind, c.ty) {
                d.error(
                    r.loc,
                    format!("{}: `map {} -> {} on null ...`: the member is {}, and the `on null` value is {}", q.name, r.column, r.member, col_kind_name(c.ty), literal_kind_name(r.on_null.kind)),
                );
                refused = true;
                continue;
            }
            if !seen.insert(r.member.clone()) {
                continue;
            }
            m.members.push(GenMember { name: r.member.clone(), ty: c.ty, optional: c.nullable && !r.has_on_null });
        }
        if !refused {
            if m.members.is_empty() {
                d.error(at, format!("{}: no column of the query goes into a member of the struct (the `map` lines take none of them)", q.name));
            }
            // The key names a member of a row dilc wrote.
            if q.model_key.set && !m.members.iter().any(|g| g.name == q.model_key.v) {
                let members: Vec<String> = m.members.iter().map(|g| g.name.clone()).collect();
                d.error(q.model_key.loc, format!("{}: `key \"{}\"` is not a member of the row dilc writes{}", q.name, q.model_key.v, did_you_mean(&q.model_key.v, &members)));
            }
        }
    }
    q.mapping = m;
}
