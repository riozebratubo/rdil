//! The pure SQL helpers of dil_qry_check.cpp: a little tokenizer, enough to see the shape
//! of a statement (STok), the one the upsert rewrite reads text positions with (RTok),
//! SQLite's affinity rules, and the readers of a statement's tables and binds.
//!
//! dilc's tokenizers walk bytes with the C locale's ctype; these walk characters with ASCII
//! rules, so a non-ASCII character is one token where dilc made one per byte (it only ever
//! lands in a normalized text that both schemas go through alike).

use super::ast::QColType;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SK {
    Ident,
    Str,
    Num,
    Punct,
    Param,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct STok {
    pub k: SK,
    /// an identifier with its quotes taken off
    pub text: String,
    /// upper-cased, for keywords
    pub up: String,
    pub param: i32,
    pub quoted: bool,
}

pub fn upper_of(s: &str) -> String {
    s.to_ascii_uppercase()
}

/// C's isspace: space, \t \n \v \f \r.
pub fn c_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

/// C's atoi over the digits at the start of `s`.
pub fn atoi(s: &str) -> i64 {
    let mut v: i64 = 0;
    for c in s.bytes().take_while(u8::is_ascii_digit) {
        v = v.saturating_mul(10).saturating_add((c - b'0') as i64);
    }
    v
}

pub fn sql_tokens(s: &str) -> Vec<STok> {
    let c: Vec<char> = s.chars().collect();
    let n = c.len();
    let mut out = Vec::new();
    let mut i = 0;
    let sub = |a: usize, b: usize| -> String { c[a..b].iter().collect() };
    while i < n {
        let ch = c[i];
        if c_space(ch) {
            i += 1;
            continue;
        }
        if ch == '-' && i + 1 < n && c[i + 1] == '-' {
            while i < n && c[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && i + 1 < n && c[i + 1] == '*' {
            i += 2;
            while i + 1 < n && !(c[i] == '*' && c[i + 1] == '/') {
                i += 1;
            }
            i = n.min(i + 2);
            continue;
        }
        if matches!(ch, '\'' | '"' | '`' | '[') {
            let close = if ch == '[' { ']' } else { ch };
            let mut body = String::new();
            i += 1;
            while i < n {
                if c[i] == close {
                    if close != ']' && i + 1 < n && c[i + 1] == close {
                        body.push(close);
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                body.push(c[i]);
                i += 1;
            }
            out.push(STok { k: if ch == '\'' { SK::Str } else { SK::Ident }, up: upper_of(&body), text: body, quoted: true, param: 0 });
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let mut j = i;
            while j < n && (c[j].is_ascii_alphanumeric() || c[j] == '_' || c[j] == '$') {
                j += 1;
            }
            let text = sub(i, j);
            out.push(STok { k: SK::Ident, up: upper_of(&text), text, ..STok::default() });
            i = j;
            continue;
        }
        if ch.is_ascii_digit() {
            let mut j = i;
            while j < n && (c[j].is_ascii_alphanumeric() || c[j] == '.') {
                j += 1;
            }
            out.push(STok { k: SK::Num, text: sub(i, j), ..STok::default() });
            i = j;
            continue;
        }
        if ch == '?' {
            let mut j = i + 1;
            while j < n && c[j].is_ascii_digit() {
                j += 1;
            }
            let param = if j > i + 1 { atoi(&sub(i + 1, j)) as i32 } else { 0 };
            out.push(STok { k: SK::Param, text: sub(i, j), param, ..STok::default() });
            i = j;
            continue;
        }
        if matches!(ch, ':' | '@' | '$') {
            let mut j = i + 1;
            while j < n && (c[j].is_ascii_alphanumeric() || c[j] == '_') {
                j += 1;
            }
            out.push(STok { k: SK::Other, text: sub(i, j), ..STok::default() });
            i = j;
            continue;
        }
        // Punctuation, two characters where SQL has them.
        let mut text = ch.to_string();
        if i + 1 < n {
            let two = sub(i, i + 2);
            if matches!(two.as_str(), "<=" | ">=" | "<>" | "!=" | "==" | "||") {
                text = two;
            }
        }
        i += text.chars().count();
        out.push(STok { k: SK::Punct, up: text.clone(), text, ..STok::default() });
    }
    out
}

pub fn is_kw(t: &STok, w: &str) -> bool {
    t.k == SK::Ident && !t.quoted && t.up == w
}

pub fn is_p(t: &STok, w: &str) -> bool {
    t.k == SK::Punct && t.text == w
}

// ---- affinity ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Aff {
    Integer,
    Text,
    Blob,
    Real,
    Numeric,
    #[default]
    None,
}

/// SQLite's rules for a declared type (section 3.1 of datatype3.html), with "no declared
/// type" told apart from an explicit BLOB.
pub fn affinity_of(decl: &str) -> Aff {
    let u = upper_of(decl);
    if u.is_empty() {
        return Aff::None;
    }
    if u.contains("INT") {
        return Aff::Integer;
    }
    if u.contains("CHAR") || u.contains("CLOB") || u.contains("TEXT") {
        return Aff::Text;
    }
    if u.contains("BLOB") {
        return Aff::Blob;
    }
    if u.contains("REAL") || u.contains("FLOA") || u.contains("DOUB") {
        return Aff::Real;
    }
    Aff::Numeric
}

pub fn aff_name(a: Aff) -> &'static str {
    match a {
        Aff::Integer => "INTEGER",
        Aff::Text => "TEXT",
        Aff::Blob => "BLOB",
        Aff::Real => "REAL",
        Aff::Numeric => "NUMERIC",
        Aff::None => "no type",
    }
}

/// Whether a described column's type is what the source declares, by affinity.
pub fn type_matches(t: QColType, a: Aff) -> bool {
    match t {
        QColType::Int | QColType::Bool => a == Aff::Integer || a == Aff::Numeric,
        QColType::Real => a == Aff::Real || a == Aff::Numeric,
        QColType::String => a == Aff::Text,
        QColType::Bytes => a == Aff::Blob,
    }
}

pub fn sql_type_of(t: QColType) -> &'static str {
    match t {
        QColType::Int | QColType::Bool => "INTEGER",
        QColType::Real => "REAL",
        QColType::String => "TEXT",
        QColType::Bytes => "BLOB",
    }
}

pub fn quote_ident(s: &str) -> String {
    rdil_sqlite::sql_gen::quote(s)
}

/// SQL text compared without its spacing, comments or keyword case.
pub fn normal_sql(sql: &str) -> String {
    let mut o = String::new();
    for t in sql_tokens(sql) {
        if !o.is_empty() {
            o.push(' ');
        }
        match t.k {
            SK::Str => {
                o.push('\'');
                o += &t.text.replace('\'', "''");
                o.push('\'');
            }
            SK::Ident => o += &t.up,
            _ => o += &t.text,
        }
    }
    o
}

/// What a CREATE TABLE's text says that the pragmas do not: per column its COLLATE, CHECK
/// and GENERATED expression; the table's CHECKs; STRICT.
#[derive(Clone, Debug, Default)]
pub struct TableTextCol {
    pub collate: String,
    pub checks: String,
    pub generated: String,
}

#[derive(Clone, Debug, Default)]
pub struct TableText {
    /// by upper-cased name
    pub cols: BTreeMap<String, TableTextCol>,
    pub checks: std::collections::BTreeSet<String>,
    pub strict: bool,
}

pub fn table_text(sql: &str) -> TableText {
    let mut out = TableText::default();
    let t = sql_tokens(sql);
    let Some(open) = t.iter().position(|x| is_p(x, "(")) else { return out };
    // The items between the outer parentheses, split at depth-1 commas.
    let mut depth = 0;
    let (mut start, mut close) = (open + 1, t.len());
    let mut items: Vec<(usize, usize)> = Vec::new();
    for (i, x) in t.iter().enumerate().skip(open) {
        if is_p(x, "(") {
            depth += 1;
        } else if is_p(x, ")") {
            depth -= 1;
            if depth == 0 {
                items.push((start, i));
                close = i;
                break;
            }
        } else if depth == 1 && is_p(x, ",") {
            items.push((start, i));
            start = i + 1;
        }
    }
    out.strict = t[close.min(t.len())..].iter().any(|x| is_kw(x, "STRICT"));
    let span = |a: usize, b: usize| -> String {
        let mut o = String::new();
        for x in &t[a..b] {
            if !o.is_empty() {
                o.push(' ');
            }
            if x.k == SK::Ident && !x.quoted {
                o += &x.up;
            } else if x.k == SK::Str {
                o += &format!("'{}'", x.text);
            } else {
                o += &x.text;
            }
        }
        o
    };
    // The parenthesised group that opens at t[i]: one past its `)`.
    let group_end = |i: usize, b: usize| -> usize {
        let mut d = 0;
        for (k, x) in t.iter().enumerate().take(b).skip(i) {
            if is_p(x, "(") {
                d += 1;
            } else if is_p(x, ")") {
                d -= 1;
                if d == 0 {
                    return k + 1;
                }
            }
        }
        b
    };
    for &(a, b) in &items {
        if a >= b {
            continue;
        }
        let first = &t[a];
        if !first.quoted && ["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"].iter().any(|w| is_kw(first, w)) {
            let mut k = a;
            while k < b {
                if is_kw(&t[k], "CHECK") && k + 1 < b && is_p(&t[k + 1], "(") {
                    let e = group_end(k + 1, b);
                    out.checks.insert(span(k + 1, e));
                    k = e;
                    continue;
                }
                k += 1;
            }
            continue;
        }
        let mut c = TableTextCol::default();
        let mut k = a + 1;
        while k < b {
            if is_kw(&t[k], "COLLATE") && k + 1 < b {
                c.collate = upper_of(&t[k + 1].text);
            } else if is_kw(&t[k], "CHECK") && k + 1 < b && is_p(&t[k + 1], "(") {
                let e = group_end(k + 1, b);
                if !c.checks.is_empty() {
                    c.checks += "; ";
                }
                c.checks += &span(k + 1, e);
                k = e;
                continue;
            } else if is_kw(&t[k], "AS") && k + 1 < b && is_p(&t[k + 1], "(") {
                let e = group_end(k + 1, b);
                c.generated = span(k + 1, e);
                for g in &t[e..b] {
                    if is_kw(g, "STORED") || is_kw(g, "VIRTUAL") {
                        c.generated += &format!(" {}", g.up);
                    }
                }
                k = e;
                continue;
            }
            k += 1;
        }
        out.cols.insert(upper_of(&first.text), c);
    }
    out
}

/// The tables a rendered statement names, with their aliases.
#[derive(Clone, Debug, Default)]
pub struct TableRef {
    pub name: String,
    pub alias: String,
}

pub fn tables_of(t: &[STok]) -> Vec<TableRef> {
    const STOP: [&str; 27] = [
        "WHERE",
        "JOIN",
        "LEFT",
        "RIGHT",
        "INNER",
        "CROSS",
        "NATURAL",
        "ON",
        "USING",
        "GROUP",
        "ORDER",
        "LIMIT",
        "SET",
        "VALUES",
        "SELECT",
        "FULL",
        "OUTER",
        "HAVING",
        "WINDOW",
        "UNION",
        "EXCEPT",
        "INTERSECT",
        "RETURNING",
        "DEFAULT",
        "OFFSET",
        "INDEXED",
        "NOT",
    ];
    let mut out = Vec::new();
    for i in 0..t.len() {
        let from = is_kw(&t[i], "FROM");
        if !(from || is_kw(&t[i], "JOIN") || is_kw(&t[i], "UPDATE") || is_kw(&t[i], "INTO")) {
            continue;
        }
        let mut j = i + 1;
        loop {
            if j < t.len() && is_kw(&t[j], "OR") {
                j += 2; // UPDATE OR REPLACE t
            }
            if j >= t.len() || t[j].k != SK::Ident {
                break;
            }
            let mut r = TableRef { name: t[j].text.clone(), alias: String::new() };
            j += 1;
            if j + 1 < t.len() && is_p(&t[j], ".") && t[j + 1].k == SK::Ident {
                r.name = t[j + 1].text.clone(); // schema.table
                j += 2;
            }
            if j < t.len() && is_kw(&t[j], "AS") {
                j += 1;
            }
            if j < t.len() && t[j].k == SK::Ident {
                let stop = !t[j].quoted && STOP.contains(&t[j].up.as_str());
                if !stop {
                    r.alias = t[j].text.clone();
                    j += 1;
                }
            }
            out.push(r);
            if from && j < t.len() && is_p(&t[j], ",") {
                j += 1;
                continue;
            }
            break;
        }
    }
    out
}

/// What column a ?N is compared with or written to.
#[derive(Clone, Debug, Default)]
pub struct ColRef {
    pub known: bool,
    pub qual: String,
    pub name: String,
    /// the table it is written to, when that is certain (UPDATE ... SET, INSERT INTO)
    pub table: String,
}

fn is_cmp(x: &STok) -> bool {
    x.k == SK::Punct && matches!(x.text.as_str(), "=" | "==" | "!=" | "<>" | "<" | ">" | "<=" | ">=")
}

/// What column each ?N is compared with or written to, where the statement has one of the
/// plain shapes.
pub fn bind_columns(t: &[STok]) -> BTreeMap<i32, ColRef> {
    let mut out: BTreeMap<i32, ColRef> = BTreeMap::new();
    // t[at] is the token right before an operator: an identifier, maybe qualified.
    let col_before = |at: usize, c: &mut ColRef| -> bool {
        if at >= t.len() || t[at].k != SK::Ident {
            return false;
        }
        c.name = t[at].text.clone();
        if at >= 2 && is_p(&t[at - 1], ".") && t[at - 2].k == SK::Ident {
            c.qual = t[at - 2].text.clone();
        }
        c.known = true;
        true
    };
    // The SET list of the statement's own UPDATE (dilc review 2026-10-19).
    let mut upd_table = String::new();
    let (mut set_from, mut set_to) = (t.len(), t.len());
    {
        let mut depth = 0;
        for k in 0..t.len() {
            if is_p(&t[k], "(") {
                depth += 1;
            } else if is_p(&t[k], ")") {
                depth -= 1;
            } else if depth == 0 && is_kw(&t[k], "UPDATE") {
                let mut j = k + 1;
                if k > 0 && is_kw(&t[k - 1], "DO") {
                    // ON CONFLICT ... DO UPDATE SET: the INSERT's table.
                    for b in 0..k.saturating_sub(1) {
                        if is_kw(&t[b], "INTO") && t[b + 1].k == SK::Ident {
                            upd_table = t[b + 1].text.clone();
                            if b + 3 < k && is_p(&t[b + 2], ".") && t[b + 3].k == SK::Ident {
                                upd_table = t[b + 3].text.clone();
                            }
                            break;
                        }
                    }
                } else {
                    if j < t.len() && is_kw(&t[j], "OR") {
                        j += 2;
                    }
                    if j < t.len() && t[j].k == SK::Ident {
                        upd_table = t[j].text.clone();
                        if j + 2 < t.len() && is_p(&t[j + 1], ".") && t[j + 2].k == SK::Ident {
                            upd_table = t[j + 2].text.clone();
                        }
                    }
                }
                let mut d2 = 0;
                for m in j..t.len() {
                    if is_p(&t[m], "(") {
                        d2 += 1;
                    } else if is_p(&t[m], ")") {
                        d2 -= 1;
                    } else if d2 == 0 && set_from == t.len() && is_kw(&t[m], "SET") {
                        set_from = m;
                    } else if d2 == 0 && set_from != t.len() && ["WHERE", "FROM", "RETURNING", "ORDER", "LIMIT"].iter().any(|w| is_kw(&t[m], w)) {
                        set_to = m;
                        break;
                    }
                }
                break;
            }
        }
    }
    let in_set = |i: usize| -> bool {
        if upd_table.is_empty() || i <= set_from || i >= set_to {
            return false;
        }
        let mut depth = 0; // at the SET list's own level
        for x in &t[set_from..i] {
            if is_p(x, "(") {
                depth += 1;
            } else if is_p(x, ")") {
                depth -= 1;
            }
        }
        depth == 0
    };

    for i in 0..t.len() {
        if t[i].k != SK::Param || t[i].param <= 0 {
            continue;
        }
        let mut c = ColRef::default();
        // column <op> ?N
        if i >= 2 && is_cmp(&t[i - 1]) && col_before(i - 2, &mut c) {
            if t[i - 1].text == "=" && c.qual.is_empty() && in_set(i) {
                c.table = upd_table.clone();
            }
            out.insert(t[i].param, c);
            continue;
        }
        // ?N <op> column
        if i + 2 < t.len() && is_cmp(&t[i + 1]) {
            let k = i + 2;
            if t[k].k == SK::Ident {
                let mut r = ColRef { known: true, ..ColRef::default() };
                if k + 2 < t.len() && is_p(&t[k + 1], ".") && t[k + 2].k == SK::Ident {
                    r.qual = t[k].text.clone();
                    r.name = t[k + 2].text.clone();
                } else {
                    r.name = t[k].text.clone();
                }
                out.insert(t[i].param, r);
                continue;
            }
        }
        // column [NOT] IN ( ... ?N ... )
        {
            let mut depth = 0;
            let mut j = i;
            let mut found = false;
            while j > 0 {
                j -= 1;
                if is_p(&t[j], ")") {
                    depth += 1;
                } else if is_p(&t[j], "(") {
                    if depth == 0 {
                        found = true;
                        break;
                    }
                    depth -= 1;
                } else if depth == 0 && !(t[j].k == SK::Param || is_p(&t[j], ",")) {
                    break;
                }
            }
            if found && j >= 1 && is_kw(&t[j - 1], "IN") {
                let at = if j >= 2 && is_kw(&t[j - 2], "NOT") { j.wrapping_sub(3) } else { j.wrapping_sub(2) };
                if j >= 2 && col_before(at, &mut c) {
                    out.insert(t[i].param, c);
                    continue;
                }
            }
        }
        // col BETWEEN ?N AND ?M
        if i >= 2 && is_kw(&t[i - 1], "BETWEEN") && col_before(i - 2, &mut c) {
            out.insert(t[i].param, c);
            continue;
        }
        if i >= 4 && is_kw(&t[i - 1], "AND") && t[i - 2].k == SK::Param && is_kw(&t[i - 3], "BETWEEN") && col_before(i - 4, &mut c) {
            out.insert(t[i].param, c);
            continue;
        }
    }

    // INSERT ... INTO t (a, b) VALUES (?1, ?2), (?3, ?4)
    for i in 0..t.len() {
        if !is_kw(&t[i], "INTO") {
            continue;
        }
        let mut j = i + 1;
        let mut into = String::new();
        if j < t.len() && t[j].k == SK::Ident {
            into = t[j].text.clone();
            j += 1;
        }
        if j + 1 < t.len() && is_p(&t[j], ".") && t[j + 1].k == SK::Ident {
            into = t[j + 1].text.clone();
            j += 2;
        }
        if j >= t.len() || !is_p(&t[j], "(") {
            continue;
        }
        let mut cols: Vec<String> = Vec::new();
        j += 1;
        while j < t.len() && !is_p(&t[j], ")") {
            if t[j].k == SK::Ident {
                cols.push(t[j].text.clone());
            }
            j += 1;
        }
        j += 1;
        if j >= t.len() || !is_kw(&t[j], "VALUES") {
            continue;
        }
        j += 1;
        while j < t.len() && is_p(&t[j], "(") {
            j += 1;
            let mut idx = 0;
            let mut depth = 0;
            let mut only_param = true; // this element is exactly one ?N
            let mut param: Option<i32> = None;
            let mut count = 0;
            let put = |param: Option<i32>, only: bool, idx: usize, out: &mut BTreeMap<i32, ColRef>| {
                if let Some(p) = param
                    && only
                    && idx < cols.len()
                {
                    out.insert(p, ColRef { known: true, name: cols[idx].clone(), table: into.clone(), qual: String::new() });
                }
            };
            while j < t.len() && !(depth == 0 && is_p(&t[j], ")")) {
                if is_p(&t[j], "(") {
                    depth += 1;
                } else if is_p(&t[j], ")") {
                    depth -= 1;
                }
                if depth == 0 && is_p(&t[j], ",") {
                    put(param, only_param, idx, &mut out);
                    idx += 1;
                    only_param = true;
                    param = None;
                    count = 0;
                } else {
                    count += 1;
                    if t[j].k == SK::Param && count == 1 {
                        param = Some(t[j].param);
                    } else {
                        only_param = false;
                    }
                }
                j += 1;
            }
            put(param, only_param, idx, &mut out);
            j += 1; // the ')'
            if j < t.len() && is_p(&t[j], ",") {
                j += 1;
            } else {
                break;
            }
        }
    }
    out
}

/// Whether a rendered statement has a `*` where a column list goes.
pub fn has_star_item(t: &[STok]) -> bool {
    (1..t.len()).any(|i| {
        is_p(&t[i], "*") && {
            let p = &t[i - 1];
            is_kw(p, "SELECT") || is_kw(p, "DISTINCT") || is_kw(p, "ALL") || is_kw(p, "RETURNING") || is_p(p, ",") || is_p(p, ".")
        }
    })
}

pub fn has_outer_join(t: &[STok]) -> bool {
    t.iter().any(|x| is_kw(x, "LEFT") || is_kw(x, "RIGHT") || is_kw(x, "FULL"))
}

/// UNION, EXCEPT or INTERSECT outside any parentheses: a compound SELECT.
pub fn is_compound(t: &[STok]) -> bool {
    let mut depth = 0;
    for x in t {
        if is_p(x, "(") {
            depth += 1;
        } else if is_p(x, ")") {
            depth -= 1;
        } else if depth == 0 && (is_kw(x, "UNION") || is_kw(x, "EXCEPT") || is_kw(x, "INTERSECT")) {
            return true;
        }
    }
    false
}

// ---- the upsert rewrite's tokens: positions into the text ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RK {
    Word,
    Name,
    Str,
    Param,
    #[default]
    Punct,
}

#[derive(Clone, Debug, Default)]
pub struct RTok {
    pub k: RK,
    /// byte offset and length in the text
    pub at: usize,
    pub len: usize,
    /// a word, upper-cased
    pub up: String,
    /// a word or a quoted name, as SQLite reads it
    pub name: String,
}

pub fn rtokens(s: &str, from: usize, to: usize) -> Vec<RTok> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = from;
    let alnum = |c: u8| c.is_ascii_alphanumeric();
    while i < to {
        let c = b[i];
        if matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            i += 1;
            continue;
        }
        if c == b'-' && i + 1 < to && b[i + 1] == b'-' {
            while i < to && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < to && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < to && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = if i + 1 < to { i + 2 } else { to };
            continue;
        }
        let mut t = RTok { at: i, ..RTok::default() };
        let mut name: Vec<u8> = Vec::new();
        let quoted = |i: &mut usize, close: u8, name: &mut Vec<u8>| {
            *i += 1;
            while *i < to {
                if b[*i] == close {
                    if close != b']' && *i + 1 < to && b[*i + 1] == close {
                        name.push(close);
                        *i += 2;
                        continue;
                    }
                    *i += 1;
                    return;
                }
                name.push(b[*i]);
                *i += 1;
            }
        };
        if c == b'\'' || ((c == b'x' || c == b'X') && i + 1 < to && b[i + 1] == b'\'') {
            if c != b'\'' {
                i += 1;
            }
            quoted(&mut i, b'\'', &mut name);
            t.k = RK::Str;
        } else if c == b'"' || c == b'`' {
            quoted(&mut i, c, &mut name);
            t.k = RK::Name;
        } else if c == b'[' {
            quoted(&mut i, b']', &mut name);
            t.k = RK::Name;
        } else if matches!(c, b'?' | b':' | b'@' | b'$') {
            i += 1;
            while i < to && (alnum(b[i]) || b[i] == b'_') {
                i += 1;
            }
            t.k = RK::Param;
        } else if alnum(c) || c == b'_' || c >= 0x80 {
            while i < to && (alnum(b[i]) || b[i] == b'_' || b[i] == b'$' || b[i] >= 0x80 || (c.is_ascii_digit() && b[i] == b'.')) {
                i += 1;
            }
            t.k = RK::Word;
            name = b[t.at..i].to_vec();
            t.up = String::from_utf8_lossy(&name).to_ascii_uppercase();
        } else {
            i += 1;
            t.k = RK::Punct;
        }
        t.name = String::from_utf8_lossy(&name).into_owned();
        t.len = i - t.at;
        out.push(t);
    }
    out
}
