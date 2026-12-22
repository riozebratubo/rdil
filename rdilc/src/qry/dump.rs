//! The resolved file, printed back: `--dump-qry` (dil_qry_emit.cpp's qry_dump).

use super::ast::*;
use super::expr::{qtype_is_list, qtype_name};
use super::map::{getter_forms, set_order, setter_forms};
use super::parser::{qcol_type_name, qkind_name, qreturns_name, qreturns_text};
use std::fmt::Write as _;
use std::rc::Rc;

/// Every run of white space as one space, none at either end (dil_qry_emit.cpp's
/// one_line).
pub fn one_line(s: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in s.chars() {
        if matches!(c, '\n' | '\r' | '\t' | ' ') {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
        }
        space = false;
        out.push(c);
    }
    out
}

/// The dump of a file analysed and checked against `context` (the `--with` files its
/// queries' Databases may come from).
pub fn qry_dump(f: &QryFile, context: &[Rc<QryFile>]) -> String {
    let mut o = String::new();
    for e in &f.enums {
        let _ = write!(o, "enum {} {{", e.name);
        for (i, v) in e.values.iter().enumerate() {
            let _ = write!(o, "{}{} = {}", if i > 0 { ", " } else { " " }, v.name, v.value);
        }
        o += " }\n";
    }
    for db in &f.databases {
        let _ = write!(o, "\nDatabase {} {{\n", db.id);
        if db.connection.set {
            let _ = writeln!(o, "    connection: {}", db.connection.v);
        }
        if db.source.set {
            let _ = writeln!(o, "    source: \"{}\"", db.source.v);
        }
        let versions = if db.versions_table.set { format!("table \"{}\"", db.versions_table.v) } else { "user_version".into() };
        let column = if db.versions_column.set { format!(" column \"{}\" (max, one row)", db.versions_column.v) } else { String::new() };
        let _ = writeln!(o, "    versions: {versions}{column}");
        for m in &db.migrations {
            for e in &m.ensures {
                let _ = writeln!(o, "    migration {}: ensure column {}.{} {}", m.version, e.table, e.column, e.decl);
            }
            if !m.sql.is_empty() || m.ensures.is_empty() {
                let _ = writeln!(o, "    migration {}: {}", m.version, one_line(&m.sql));
            }
        }
        if db.has_baseline {
            let _ = writeln!(o, "    baseline {}: {}", db.baseline.version, one_line(&db.baseline.sql));
            for a in &db.baseline.allows {
                let what = match a.kind {
                    QryAllowKind::Column => format!("column {}.{}", a.table, a.name),
                    QryAllowKind::Index => format!("index {}", a.name),
                    QryAllowKind::Table => format!("table {}", a.table),
                };
                let _ = writeln!(o, "    baseline allows extra {what}");
            }
        }
        for t in &db.tables {
            let _ = write!(o, "    table {}", t.name);
            if t.force {
                o += " force";
            }
            if t.unchecked {
                o += " unchecked";
            }
            if t.source.set {
                let _ = write!(o, " source \"{}\"", t.source.v);
            }
            o.push('\n');
            for c in &t.columns {
                let flag = |b: bool, w: &'static str| if b { w } else { "" };
                let _ = writeln!(
                    o,
                    "        column {} {}{}{}{}{}",
                    qcol_type_name(c.ty),
                    c.name,
                    flag(c.key, " key"),
                    flag(c.null, " null"),
                    flag(c.has_default, " default"),
                    flag(c.readonly, " readonly")
                );
            }
        }
        for func in &db.functions {
            let _ = writeln!(o, "    function {}({})", func.name, func.nargs);
        }
        for c in &db.collations {
            let _ = writeln!(o, "    collation {}", c.name);
        }
        o += "}\n";
    }
    for g in &f.groups {
        let _ = write!(o, "\ngroup {} {{", g.name);
        if g.table.set {
            let _ = write!(o, " table: \"{}\"", g.table.v);
        }
        if g.database.set {
            let _ = write!(o, " database: {}", g.database.v);
        }
        o += " }\n";
    }
    for q in &f.queries {
        let group = if q.group.is_empty() { String::new() } else { format!("{}.", q.group) };
        let _ = write!(o, "\n{}{group}{}", if q.has_query { "query " } else { "fragment " }, q.name);
        if q.has_query {
            let db = match q.db {
                Some(QryDbRef::Own(i)) => f.databases[i].id.clone(),
                Some(QryDbRef::Context(fi, i)) => context[fi].databases[i].id.clone(),
                None => "?".into(),
            };
            let _ = write!(o, "  id={}  database={db}", q.final_id);
        }
        if q.table.set {
            let _ = write!(o, "  table={}", q.table.v);
        }
        if q.unchecked {
            o += "  unchecked";
        } else if q.has_query {
            o += if q.checked.ran {
                "  checked"
            } else if q.checked.free_hole {
                "  NOT-CHECKED"
            } else {
                ""
            };
        }
        o += " {\n";
        for p in &q.props {
            let tn = if p.ty.kind == QType::Enum { p.ty.en.clone() } else { qtype_name(p.ty.kind).to_string() };
            let _ = write!(o, "    property {tn} {}", p.name);
            if p.omit {
                o += " : null";
            } else if p.has_default {
                o += " : ";
                if p.ty.kind == QType::String {
                    let _ = write!(o, "\"{}\"", p.def.text);
                } else if p.ty.kind == QType::Enum {
                    let _ = write!(o, "{}.{}", p.ty.en, p.def.text);
                } else if qtype_is_list(p.ty.kind) {
                    let _ = write!(o, "[{} items]", p.def.items.len());
                } else {
                    o += &p.def.text;
                }
            } else {
                o += "  (required)";
            }
            if !p.from.is_empty() {
                let _ = write!(o, "  [from {}]", p.from);
            }
            o.push('\n');
        }
        let from = |s: &str| if s.is_empty() { String::new() } else { format!("  [from {s}]") };
        for r in &q.requires {
            let _ = writeln!(o, "    require {} \"{}\"{}", r.text, r.message, from(&r.from));
        }
        if q.returns.set {
            let _ = writeln!(o, "    returns: {}", qreturns_text(q));
        }
        if q.entity.set {
            let _ = writeln!(o, "    entity: native \"{}\"{}", q.entity.v, if q.entity_boxed { " boxed" } else { "" });
        }
        if q.kind.set {
            let _ = writeln!(o, "    kind: {}", qkind_name(QKind::from_i32(q.kind.v)));
        }
        for w in &q.wheres {
            let when = if w.when.is_some() { format!(" when {}", w.when_text) } else { String::new() };
            let _ = writeln!(o, "    where \"{}\"{when}{}", w.text, from(&w.from));
        }
        if q.where_all {
            o += "    where all\n";
        }
        for s in &q.sets {
            let _ = writeln!(o, "    set \"{}\"{}", s.text, from(&s.from));
        }
        if q.order.set {
            let _ = writeln!(o, "    order: \"{}\"", one_line(&q.order.v));
        }
        for (l, kw) in [(&q.limit, "limit: "), (&q.offset, "offset: ")] {
            if l.set {
                let v = if l.v.is_prop { l.v.prop.clone() } else { l.v.value.to_string() };
                let _ = writeln!(o, "    {kw}{v}");
            }
        }
        if q.instance.set {
            let as_ = if q.instance_as.set { format!(" as {}", q.instance_as.v) } else { String::new() };
            let _ = writeln!(o, "    {}{}{as_}", if q.instance_many { "instances: " } else { "instance: " }, q.instance.v);
        }
        if q.returning.set {
            let _ = writeln!(o, "    returning \"{}\"", q.returning.v);
        }
        if q.conflict.set {
            let _ = writeln!(o, "    conflict: \"{}\"", q.conflict.v);
        }
        if q.into_model.set {
            let key = if q.model_key.set { format!(" key \"{}\"", q.model_key.v) } else { String::new() };
            let _ = writeln!(o, "    into model \"{}\"{key}", q.into_model.v);
        }
        if q.plan.column_mode {
            let _ = writeln!(o, "    statement: column write into {}", q.plan.table);
            for g in &q.plan.cols {
                let inst = if q.instance.set { format!("{}.", q.instance.v) } else { String::new() };
                let flag = |b: bool, w: &'static str| if b { w } else { "" };
                let via = if g.via.is_empty() { String::new() } else { format!("  via {}", g.via) };
                let forms = if q.instance.set { format!("  [{}]", getter_forms(&g.member)) } else { String::new() };
                let _ = writeln!(
                    o,
                    "    column {} <- {inst}{}{}{}{}{}{}{}{via}{forms}",
                    g.column,
                    g.member,
                    flag(g.key, "  key"),
                    flag(g.omit, "  omit-when-default"),
                    flag(g.writeback, "  writeback"),
                    flag(g.natural, "  natural"),
                    flag(g.text_enum, "  text-enum"),
                    flag(g.has_on_null, "  on-null")
                );
            }
            for c in &q.plan.conflict {
                let _ = writeln!(o, "    conflict column {c}");
            }
        }
        for mp in &q.maps {
            o += "    map ";
            match mp.kind {
                QryMapKind::Natural => o += "natural",
                QryMapKind::NaturalCamel => o += "natural camel",
                QryMapKind::Column => {
                    let _ = write!(o, "{} -> {}", mp.column, mp.member);
                    if mp.has_on_null {
                        let en = if mp.on_null.kind == QType::Enum { format!("{}.", mp.on_null_enum) } else { String::new() };
                        let v = if mp.on_null.kind == QType::String { format!("\"{}\"", mp.on_null.text) } else { mp.on_null.text.clone() };
                        let _ = write!(o, " on null {en}{v}");
                    }
                    if !mp.via.is_empty() {
                        let _ = write!(o, " via \"{}\"", mp.via);
                    }
                }
            }
            o += &from(&mp.from);
            o.push('\n');
        }
        if q.mapping.rows {
            let mg = &q.mapping;
            let entity = if mg.generated { "a generated struct".to_string() } else { mg.entity.clone() };
            let boxed = if q.entity_boxed && !mg.generated { " (boxed)" } else { "" };
            let by = if mg.fixed { "columns by position" } else { "columns by name" };
            let _ = writeln!(o, "    rows: {} of {entity}{boxed}, {by}", qreturns_name(mg.shape));
            for (i, c) in q.checked.columns.iter().enumerate() {
                let _ = write!(o, "    column {}: {}", i + 1, c.name);
                if c.type_known {
                    let _ = write!(o, " {}{}", qcol_type_name(c.ty), if c.nullable { "?" } else { "" });
                }
                o.push('\n');
            }
            for g in &mg.members {
                let _ = writeln!(o, "    member {}: {}{}", g.name, qcol_type_name(g.ty), if g.optional { "?" } else { "" });
            }
            // In the order the members are set, each with the accessors tried.
            for (k, &i) in set_order(mg).iter().enumerate() {
                let r = &mg.rules[mg.hit_rules[i] as usize];
                let _ = write!(
                    o,
                    "    rule column {} -> {}{}{}  set {}",
                    mg.hit_at[i] + 1,
                    r.member,
                    if r.natural { "  (natural)" } else { "" },
                    if r.via.is_empty() { String::new() } else { format!("  via {}", r.via) },
                    k + 1
                );
                if !mg.generated {
                    let _ = write!(o, "  [{}]", setter_forms(&r.member));
                }
                o.push('\n');
            }
        }
        if q.sql_text.set {
            let _ = writeln!(o, "    sql: {}", one_line(&q.sql_text.v));
        }
        if q.checked.hole_count != 0 {
            let free = if q.checked.free_hole { format!("  (free: {})", q.checked.why_free) } else { String::new() };
            let _ = writeln!(o, "    holes: {}{free}", q.checked.hole_count);
        }
        for (i, v) in q.checked.variants.iter().enumerate() {
            let _ = writeln!(o, "    variant {}: {}", i + 1, one_line(v));
        }
        for (id, as_) in &q.checked.bind_as {
            let _ = writeln!(o, "    bind #{id} as {}", if *as_ == 0 { "int" } else { "text" });
        }
        o += "}\n";
    }
    o
}
