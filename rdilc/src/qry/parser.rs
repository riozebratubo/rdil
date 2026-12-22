//! The .qry parser (dil_qry_parser.cpp), with the names its enums print as.
//!
//! A flat loop over keywords, like the .req parser's: errors are reported and the item is
//! skipped to the next line that starts with a keyword. A block that holds blocks is a
//! group; anything else is a query, a Database or an enum.

use super::ast::*;
use super::expr::{qry_expr_text, qry_parse_expr, qry_parse_template, qtype_elem, qtype_name};
use crate::ast::{NativeBlock, Unit};
use crate::diag::{Diags, Loc};
use crate::lexer::{Tok, Token};
use crate::sema::cfmt::format_g_prec;

pub fn qcol_type_name(t: QColType) -> &'static str {
    match t {
        QColType::Int => "int",
        QColType::Real => "real",
        QColType::String => "string",
        QColType::Bool => "bool",
        QColType::Bytes => "bytes",
    }
}

pub fn qreturns_name(r: QReturns) -> &'static str {
    match r {
        QReturns::None => "none",
        QReturns::ScalarInt => "scalar int",
        QReturns::ScalarReal => "scalar real",
        QReturns::ScalarString => "scalar string",
        QReturns::ScalarBool => "scalar bool",
        QReturns::List => "list",
        QReturns::One => "one",
        QReturns::Exists => "exists",
        QReturns::Changes => "changes",
        QReturns::Values => "list T",
        QReturns::Pairs => "map K -> V",
    }
}

pub fn qkind_name(k: QKind) -> &'static str {
    match k {
        QKind::Select => "select",
        QKind::Insert => "insert",
        QKind::Update => "update",
        QKind::Upsert => "upsert",
        QKind::Delete => "delete",
    }
}

pub fn qreturns_is_scalar(r: QReturns) -> bool {
    matches!(r, QReturns::ScalarInt | QReturns::ScalarReal | QReturns::ScalarString | QReturns::ScalarBool)
}

pub fn qreturns_is_rows(r: QReturns) -> bool {
    r == QReturns::List || r == QReturns::One
}

pub fn qreturns_is_values(r: QReturns) -> bool {
    r == QReturns::Values || r == QReturns::Pairs
}

/// `returns:` as it was written, with the types of `list T` / `map K -> V`.
pub fn qreturns_text(q: &QryQuery) -> String {
    let r = if q.returns.set { QReturns::from_i32(q.returns.v) } else { QReturns::None };
    let opt = if q.values_optional { "?" } else { "" };
    match r {
        QReturns::Values => format!("list {}{opt}", qcol_type_name(q.values_type)),
        QReturns::Pairs => format!("map {} -> {}{opt}", qcol_type_name(q.values_key), qcol_type_name(q.values_type)),
        _ => qreturns_name(r).into(),
    }
}

/// A string literal's escapes, which the lexer left alone. Any backslash other than
/// \n \t \r \0 \\ \" \' \{ \} is the SQL's own and stays (dilc review 2026-10-19).
pub fn unescape(raw: &str) -> String {
    super::expr::unescape_plain(raw)
}

/// The keywords an item starts with, for finding the next one after an error.
fn starts_item(s: &str) -> bool {
    const WORDS: &[&str] = &[
        "id",
        "database",
        "table",
        "query",
        "returns",
        "unchecked",
        "use",
        "property",
        "require",
        "source",
        "connection",
        "versions",
        "column",
        "function",
        "collation",
        "force",
        "Migration",
        "version",
        "sql",
        "ensure",
        "Baseline",
        "allow",
        "entity",
        "map",
        "kind",
        "where",
        "set",
        "order",
        "limit",
        "offset",
        "instance",
        "instances",
        "conflict",
        "into",
        "returning",
        "unique",
    ];
    WORDS.contains(&s)
}

/// `a, b` -> ["a", "b"]: commas split, spaces and tabs trimmed, empties dropped.
fn column_list(v: &str) -> Vec<String> {
    v.split(',').map(|s| s.trim_matches([' ', '\t'])).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

struct Parser<'a> {
    t: &'a [Token],
    i: usize,
    d: &'a mut Diags,
    f: QryFile,
}

impl Parser<'_> {
    // ---- the token stream ----

    fn cur(&self) -> &Token {
        &self.t[self.i.min(self.t.len() - 1)]
    }
    fn peek(&self, n: usize) -> &Token {
        &self.t[(self.i + n).min(self.t.len() - 1)]
    }
    fn at_end(&self) -> bool {
        self.cur().kind == Tok::End
    }
    fn next(&mut self) {
        if self.i + 1 < self.t.len() {
            self.i += 1;
        }
    }
    fn is_ident(&self, s: &str) -> bool {
        self.cur().kind == Tok::Ident && self.cur().text == s
    }
    fn is_punct(&self, s: &str) -> bool {
        self.cur().kind == Tok::Punct && self.cur().text == s
    }
    fn next_is_punct(&self, s: &str) -> bool {
        self.peek(1).kind == Tok::Punct && self.peek(1).text == s
    }
    fn eat_ident(&mut self, s: &str) -> bool {
        if !self.is_ident(s) {
            return false;
        }
        self.next();
        true
    }
    fn eat_punct(&mut self, s: &str) -> bool {
        if !self.is_punct(s) {
            return false;
        }
        self.next();
        true
    }
    fn eat_semis(&mut self) {
        while self.is_punct(";") {
            self.next();
        }
    }
    fn err(&mut self, loc: Loc, msg: impl Into<String>) {
        self.d.error(loc, msg);
    }
    fn cur_loc(&self) -> Loc {
        self.cur().loc
    }

    fn skip_item(&mut self) {
        // Past whatever is at the cursor, then to the next thing that looks like the start
        // of an item, or the end of the block. A nested block (`Name {`) is a place to stop
        // too (dilc review 2026-10-19).
        if !self.at_end() && !self.is_punct("}") && !(self.cur().kind == Tok::Ident && self.next_is_punct("{")) {
            if self.is_punct("{") {
                self.skip_braced();
            } else {
                self.next();
            }
        }
        loop {
            while !self.at_end()
                && !self.is_punct("}")
                && !self.is_punct(";")
                && !self.is_punct("{")
                && !(self.cur().kind == Tok::Ident && (starts_item(&self.cur().text) || self.next_is_punct("{")))
            {
                self.next();
            }
            // A `{` with no name before it opens nothing this parser reads: past it.
            if !self.is_punct("{") {
                break;
            }
            self.skip_braced();
        }
    }

    /// From a `{` past its matching `}`.
    fn skip_braced(&mut self) {
        let mut depth = 0;
        while !self.at_end() {
            if self.is_punct("{") {
                depth += 1;
            } else if self.is_punct("}") {
                depth -= 1;
                if depth == 0 {
                    self.next();
                    return;
                }
            }
            self.next();
        }
    }

    fn skip_to_block_end(&mut self) {
        let mut depth = 0;
        while !self.at_end() {
            if self.is_punct("{") {
                depth += 1;
            } else if self.is_punct("}") {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            self.next();
        }
        self.eat_punct("}");
    }

    // ---- pieces ----

    fn string_value(&mut self) -> Option<String> {
        if self.cur().kind != Tok::String {
            self.err(self.cur_loc(), "expected a quoted string");
            return None;
        }
        let v = unescape(&self.cur().text);
        self.next();
        Some(v)
    }

    /// A `...` template string where SQL with binds goes: the lexer rewrites its {x} into
    /// escaped braces, so every bind would be lost (dilc review 2026-10-19).
    fn backtick_sql(&mut self, what: &str) -> bool {
        if self.cur().kind != Tok::String || self.cur().quote != b'`' {
            return false;
        }
        self.err(self.cur_loc(), format!("{what} is written in \"...\" or '...': a `...` string reads its {{x}} as literal braces, so its binds would be lost"));
        true
    }

    /// A name written bare or quoted.
    fn name_value(&mut self, what: &str) -> Option<String> {
        let v = match self.cur().kind {
            Tok::Ident => self.cur().text.clone(),
            Tok::String => unescape(&self.cur().text),
            _ => {
                self.err(self.cur_loc(), format!("expected {what}"));
                return None;
            }
        };
        self.next();
        Some(v)
    }

    fn colon_after(&mut self, kw: &str, loc: Loc, example: Option<&str>) -> bool {
        if self.eat_punct(":") {
            return true;
        }
        let ex = example.map(|e| format!(", such as {e}")).unwrap_or_default();
        self.err(loc, format!("a setting is written `{kw}: value`{ex}"));
        false
    }

    fn set_once<T: Clone>(&mut self, into: &mut QOpt<T>, v: T, loc: Loc, kw: &str) {
        if into.set {
            self.err(loc, format!("`{kw}:` is said twice in this block (it was said on line {})", into.loc.line));
        }
        into.put(v, loc);
    }

    // ---- enum ----

    fn parse_enum(&mut self) {
        let mut e = QryEnum { loc: self.cur_loc(), ..QryEnum::default() };
        self.next(); // enum
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "expected the enum's name");
            self.skip_to_block_end();
            return;
        }
        e.name = self.cur().text.clone();
        self.next();
        if !self.eat_punct("{") {
            self.err(e.loc, format!("expected {{ after enum {}", e.name));
            self.skip_to_block_end();
            return;
        }
        let mut nextv: i64 = 0;
        // The line the last value ended on, while no comma has come since (dilc review
        // 2026-10-19).
        let mut last_line = -1;
        let mut maxed = false; // nextv is past i64::MAX
        loop {
            self.eat_semis();
            if self.at_end() {
                self.err(e.loc, format!("unterminated enum {}", e.name));
                break;
            }
            if self.eat_punct("}") {
                break;
            }
            if self.eat_punct(",") {
                last_line = -1;
                continue;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "an enum holds names, separated by commas");
                self.next();
                continue;
            }
            if last_line == self.cur().loc.line {
                self.err(self.cur_loc(), format!("the values of an enum are separated by commas: `{} {{ A, B }}` (or one per line)", e.name));
            }
            let mut v = QryEnumValue { loc: self.cur_loc(), name: self.cur().text.clone(), ..QryEnumValue::default() };
            self.next();
            if self.eat_punct("=") {
                let neg = self.eat_punct("-");
                if self.cur().kind != Tok::Number || !self.cur().is_int {
                    self.err(self.cur_loc(), "an enum value's number is a whole number");
                    continue;
                }
                if self.cur().unit != Unit::None {
                    self.err(self.cur_loc(), "an enum value's number has no unit");
                    self.next();
                    continue;
                }
                let Some(n) = qry_whole_number(self.cur(), neg) else {
                    self.err(self.cur_loc(), "an enum value's number is a whole number a 64-bit int can hold");
                    self.next();
                    continue;
                };
                nextv = n;
                v.explicit_value = true;
                last_line = self.cur().loc.line;
                self.next();
            } else {
                last_line = v.loc.line;
            }
            if maxed && !v.explicit_value {
                self.err(v.loc, format!("{} has no number: the value before it is the largest a 64-bit int holds; give it one (`{} = 0`)", v.name, v.name));
            }
            v.value = nextv;
            maxed = nextv == i64::MAX;
            if !maxed {
                nextv += 1;
            }
            e.values.push(v);
        }
        self.f.enums.push(e);
    }

    // ---- properties ----

    fn prop_type(&mut self) -> Option<QTypeRef> {
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "expected a property type: int, real, bool, string, list<...> or an enum");
            return None;
        }
        let s = self.cur().text.clone();
        let mut out = QTypeRef::default();
        if s == "list" {
            let loc = self.cur_loc();
            self.next();
            if !self.eat_punct("<") || self.cur().kind != Tok::Ident {
                self.err(loc, "a list is written list<int>, list<real> or list<string>");
                return None;
            }
            let e = self.cur().text.clone();
            self.next();
            if !self.eat_punct(">") {
                self.err(loc, "expected > to close the list's type");
                return None;
            }
            out.kind = match e.as_str() {
                "int" => QType::IntList,
                "real" => QType::RealList,
                "string" => QType::StringList,
                _ => {
                    self.err(loc, format!("a list<{e}> is not one this layer binds: list<int>, list<real> or list<string>"));
                    return None;
                }
            };
            return Some(out);
        }
        self.next();
        match s.as_str() {
            "int" => out.kind = QType::Int,
            "real" => out.kind = QType::Real,
            "bool" => out.kind = QType::Bool,
            "string" => out.kind = QType::String,
            _ => {
                out.kind = QType::Enum; // sema checks that it is one
                out.en = s;
            }
        }
        Some(out)
    }

    fn literal(&mut self, kind: QType, en: &str, out: &mut QLiteral) -> bool {
        out.kind = kind;
        match kind {
            QType::Int | QType::Real => {
                let neg = self.eat_punct("-");
                if self.cur().kind != Tok::Number {
                    self.err(self.cur_loc(), format!("{} default is a number", if kind == QType::Int { "an int" } else { "a real" }));
                    return false;
                }
                if kind == QType::Int && !self.cur().is_int {
                    self.err(self.cur_loc(), "an int default is a whole number");
                    return false;
                }
                if self.cur().unit != Unit::None {
                    self.err(self.cur_loc(), "a number here has no unit");
                    return false;
                }
                if kind == QType::Int {
                    match qry_whole_number(self.cur(), neg) {
                        Some(w) => out.text = w.to_string(),
                        None => {
                            // The double the lexer read wraps or rounds past here.
                            self.err(self.cur_loc(), "an int default is a whole number a 64-bit int can hold");
                            return false;
                        }
                    }
                } else {
                    let n = self.cur().num;
                    out.text = format_g_prec(if neg { -n } else { n }, 17);
                }
                self.next();
                true
            }
            QType::Bool => {
                if self.is_ident("true") || self.is_ident("false") {
                    out.text = self.cur().text.clone();
                    self.next();
                    return true;
                }
                self.err(self.cur_loc(), "a bool default is true or false");
                false
            }
            QType::String => match self.string_value() {
                Some(s) => {
                    out.text = s;
                    true
                }
                None => false,
            },
            QType::Enum => {
                if self.cur().kind != Tok::Ident {
                    self.err(self.cur_loc(), format!("an enum default is one of its values: {en}.Value"));
                    return false;
                }
                let first = self.cur().text.clone();
                let loc = self.cur_loc();
                self.next();
                if !self.eat_punct(".") || self.cur().kind != Tok::Ident {
                    self.err(loc, format!("an enum default is written {en}.Value"));
                    return false;
                }
                if first != en {
                    self.err(loc, format!("this property is a {en}, and {first} is not it"));
                    return false;
                }
                out.text = self.cur().text.clone();
                self.next();
                true
            }
            _ => {
                // A list.
                if !self.eat_punct("[") {
                    self.err(self.cur_loc(), "a list default is a list: [1, 2]");
                    return false;
                }
                let el = qtype_elem(kind);
                if self.eat_punct("]") {
                    return true;
                }
                loop {
                    let mut one = QLiteral::default();
                    if !self.literal(el, en, &mut one) {
                        return false;
                    }
                    out.items.push(one);
                    if self.eat_punct(",") {
                        continue;
                    }
                    if self.eat_punct("]") {
                        return true;
                    }
                    self.err(self.cur_loc(), "expected , or ] in a list default");
                    return false;
                }
            }
        }
    }

    fn parse_property(&mut self, q: &mut QryQuery) {
        let mut p = QryProp { loc: self.cur_loc(), ..QryProp::default() };
        self.next(); // property
        let Some(t) = self.prop_type() else {
            self.skip_item();
            return;
        };
        p.ty = t;
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "expected the property's name");
            self.skip_item();
            return;
        }
        p.name = self.cur().text.clone();
        p.loc = self.cur_loc();
        self.next();
        if ["and", "or", "not", "true", "false", "null", "table"].contains(&p.name.as_str()) {
            self.err(p.loc, format!("`{}` cannot be a property's name in a .qry (it is a word the expressions use)", p.name));
            self.skip_item();
            return;
        }
        let colon_loc = self.cur_loc();
        if self.eat_punct(":") {
            // `property int x:` and the line ends: the next item is not the default.
            if self.at_end()
                || self.is_punct("}")
                || (self.cur().loc.line != colon_loc.line && self.cur().kind == Tok::Ident && (starts_item(&self.cur().text) || self.next_is_punct("{")))
            {
                let tn = if p.ty.kind == QType::Enum { p.ty.en.clone() } else { qtype_name(p.ty.kind).to_string() };
                self.err(colon_loc, format!("`property {tn} {}:` is followed by its default value, or `null` for one that may be left unset", p.name));
                return;
            }
            if self.is_ident("null") {
                p.omit = true;
                self.next();
            } else {
                p.has_default = true;
                let (k, en) = (p.ty.kind, p.ty.en.clone());
                let mut def = QLiteral::default();
                if !self.literal(k, &en, &mut def) {
                    self.skip_item();
                    return;
                }
                p.def = def;
            }
        }
        q.props.push(p);
    }

    // ---- require ----

    fn parse_require(&mut self, q: &mut QryQuery) {
        let mut r = QryRequire { loc: self.cur_loc(), ..QryRequire::default() };
        self.next(); // require
        let (e, to) = qry_parse_expr(self.t, self.i, self.d, &mut self.f);
        self.i = to;
        let Some(e) = e else {
            self.skip_item();
            return;
        };
        r.text = qry_expr_text(&e);
        r.cond = Some(e);
        if self.cur().kind != Tok::String {
            self.err(self.cur_loc(), "a `require` says why it failed: require <condition> \"<message>\"");
            self.skip_item();
            return;
        }
        r.message = unescape(&self.cur().text);
        self.next();
        q.requires.push(r);
    }

    // ---- map ----

    /// `on null <literal>`: a number, a string, true/false or Enum.Value.
    fn on_null_literal(&mut self, m: &mut QryMap) -> bool {
        let neg = self.is_punct("-");
        let lead = if neg { self.peek(1).clone() } else { self.cur().clone() };
        if lead.kind == Tok::Number {
            return self.literal(if lead.is_int { QType::Int } else { QType::Real }, "", &mut m.on_null);
        }
        if neg {
            self.err(self.cur_loc(), "a `-` here goes before a number");
            return false;
        }
        if self.cur().kind == Tok::String {
            return self.literal(QType::String, "", &mut m.on_null);
        }
        if self.is_ident("true") || self.is_ident("false") {
            return self.literal(QType::Bool, "", &mut m.on_null);
        }
        if self.cur().kind == Tok::Ident && self.peek(1).kind == Tok::Punct && self.peek(1).text == "." {
            m.on_null_enum = self.cur().text.clone();
            let en = m.on_null_enum.clone();
            return self.literal(QType::Enum, &en, &mut m.on_null);
        }
        self.err(self.cur_loc(), "`on null` is followed by a value: a number, a string, true, false or Enum.Value");
        false
    }

    /// `column -> member [on null <value>] [via "app::Codec"]`
    fn parse_map_column(&mut self, q: &mut QryQuery) -> bool {
        let mut m = QryMap { kind: QryMapKind::Column, loc: self.cur_loc(), ..QryMap::default() };
        if self.cur().kind != Tok::Ident && self.cur().kind != Tok::String {
            self.err(self.cur_loc(), "a `map` line is `map natural`, `map natural camel` or `map column -> member`");
            return false;
        }
        m.column = if self.cur().kind == Tok::String { unescape(&self.cur().text) } else { self.cur().text.clone() };
        self.next();
        if !self.eat_punct("->") {
            self.err(self.cur_loc(), format!("expected -> after the column `{}`: `map {} -> member`", m.column, m.column));
            return false;
        }
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "expected the member the column goes into");
            return false;
        }
        m.member = self.cur().text.clone();
        self.next();
        if self.is_punct(".") {
            self.err(
                self.cur_loc(),
                format!(
                    "`map {} -> {}.`...: a map target is one member name; a nested member is not mapped -- map a member of the entity itself, and fill the inner one from it in Rust",
                    m.column, m.member
                ),
            );
            return false;
        }
        let mut has_via = false;
        loop {
            if self.is_ident("on") && self.peek(1).kind == Tok::Ident && self.peek(1).text == "null" {
                if m.has_on_null {
                    self.err(self.cur_loc(), "`on null` is said twice on this line");
                }
                self.next();
                self.next();
                if !self.on_null_literal(&mut m) {
                    return false;
                }
                m.has_on_null = true;
                continue;
            }
            if self.is_ident("via") {
                if has_via {
                    self.err(self.cur_loc(), "`via` is said twice on this line");
                }
                self.next();
                let Some(v) = self.string_value() else { return false };
                m.via = v;
                if m.via.is_empty() {
                    self.err(self.cur_loc(), "`via` names a class: `via \"app::Codec\"`");
                    return false;
                }
                has_via = true;
                continue;
            }
            break;
        }
        q.maps.push(m);
        true
    }

    fn parse_map(&mut self, q: &mut QryQuery, loc: Loc) {
        if self.is_ident("natural") {
            let mut m = QryMap { loc, kind: QryMapKind::Natural, ..QryMap::default() };
            self.next();
            if self.is_ident("camel") {
                m.kind = QryMapKind::NaturalCamel;
                self.next();
            }
            q.maps.push(m);
            return;
        }
        if self.eat_punct("{") {
            loop {
                self.eat_semis();
                if self.at_end() {
                    self.err(loc, "unterminated `map {`");
                    return;
                }
                if self.eat_punct("}") {
                    return;
                }
                if !self.parse_map_column(q) {
                    self.skip_item();
                }
            }
        }
        if !self.parse_map_column(q) {
            self.skip_item();
        }
    }

    // ---- generated statements ----

    /// `limit: 20` or `limit: count` (an int property).
    fn parse_limit_value(&mut self, kw: &str) -> Option<QryLimit> {
        let mut out = QryLimit::default();
        if self.cur().kind == Tok::Number {
            if !self.cur().is_int || self.cur().num < 0.0 || self.cur().unit != Unit::None {
                self.err(self.cur_loc(), format!("`{kw}:` is a whole number, zero or more, or an int property"));
                return None;
            }
            match qry_whole_number(self.cur(), false) {
                Some(v) => out.value = v,
                None => {
                    self.err(self.cur_loc(), format!("`{kw}:` is a whole number a 64-bit int can hold"));
                    return None;
                }
            }
            self.next();
            return Some(out);
        }
        if self.cur().kind == Tok::Ident {
            out.is_prop = true;
            out.prop = self.cur().text.clone();
            self.next();
            return Some(out);
        }
        self.err(self.cur_loc(), format!("`{kw}:` is a whole number, zero or more, or the name of an int property"));
        None
    }

    /// A string token read as a fragment (no holes): the clause, and whether it read.
    fn clause(&mut self, loc: Loc) -> (QryClause, bool) {
        let s = self.cur().clone();
        let mut c = QryClause { loc, text: s.text.clone(), ..QryClause::default() };
        let ok = qry_parse_template(&s.text, s.loc, false, Some(self.d), &mut self.f, &mut c.frag, None, None);
        self.next();
        (c, ok)
    }

    /// `where "cond" [when expr]` and `where all`.
    fn parse_where(&mut self, q: &mut QryQuery, loc: Loc) {
        if self.is_ident("all") {
            self.next();
            if q.where_all {
                self.err(loc, "`where all` is said twice");
            }
            q.where_all = true;
            q.where_all_loc = loc;
            return;
        }
        if self.cur().kind != Tok::String {
            self.err(self.cur_loc(), "`where` is `where \"user_id = {userId}\"`, with `when <condition>` after it to make it conditional -- or `where all`");
            self.skip_item();
            return;
        }
        if self.backtick_sql("a `where`") {
            self.skip_item();
            return;
        }
        let (mut c, ok) = self.clause(loc);
        if self.is_ident("when") {
            self.next();
            let (e, to) = qry_parse_expr(self.t, self.i, self.d, &mut self.f);
            self.i = to;
            let Some(e) = e else {
                self.skip_item();
                return;
            };
            c.when_text = qry_expr_text(&e);
            c.when = Some(e);
        }
        if ok {
            q.wheres.push(c);
        }
    }

    /// `set "text = {text}"`.
    fn parse_set(&mut self, q: &mut QryQuery, loc: Loc) {
        if self.cur().kind != Tok::String {
            self.err(self.cur_loc(), "`set` is `set \"text = {text}\"`: an assignment, with binds");
            self.skip_item();
            return;
        }
        if self.backtick_sql("a `set`") {
            self.skip_item();
            return;
        }
        let (c, ok) = self.clause(loc);
        if ok {
            q.sets.push(c);
        }
    }

    /// Everything a generated statement says. True when `kw` was one of them.
    fn parse_generated(&mut self, q: &mut QryQuery, kw: &str, loc: Loc) -> bool {
        match kw {
            "where" => self.parse_where(q, loc),
            "set" => self.parse_set(q, loc),
            "kind" => {
                if !self.colon_after(kw, loc, Some("`kind: select`")) {
                    self.skip_item();
                    return true;
                }
                if self.cur().kind != Tok::Ident {
                    self.err(self.cur_loc(), "`kind:` is select, insert, update, upsert or delete");
                    self.skip_item();
                    return true;
                }
                let Some(which) = ["select", "insert", "update", "upsert", "delete"].iter().rposition(|k| *k == self.cur().text) else {
                    self.err(self.cur_loc(), format!("\"{}\" is not a kind of statement to generate: select, insert, update, upsert or delete", self.cur().text));
                    self.skip_item();
                    return true;
                };
                self.next();
                let mut k = std::mem::take(&mut q.kind);
                self.set_once(&mut k, which as i32, loc, kw);
                q.kind = k;
                q.has_query = true;
            }
            "order" => {
                if !self.colon_after(kw, loc, Some("`order: \"id DESC\"`")) {
                    self.skip_item();
                    return true;
                }
                if self.cur().kind != Tok::String {
                    self.err(self.cur_loc(), "`order:` is a quoted string of SQL: what follows ORDER BY");
                    self.skip_item();
                    return true;
                }
                if self.backtick_sql("`order:`") {
                    self.skip_item();
                    return true;
                }
                let s = self.cur().clone();
                let mut tmpl = QTemplate::new();
                let ok = qry_parse_template(&s.text, s.loc, true, Some(self.d), &mut self.f, &mut tmpl, None, None);
                let plain = unescape(&s.text);
                self.next();
                let mut o = std::mem::take(&mut q.order);
                self.set_once(&mut o, plain, loc, kw);
                q.order = o;
                q.order_tmpl = if ok { tmpl } else { Vec::new() };
            }
            "limit" | "offset" => {
                let example = if kw == "limit" { "`limit: 20`" } else { "`offset: skip`" };
                if !self.colon_after(kw, loc, Some(example)) {
                    self.skip_item();
                    return true;
                }
                let Some(v) = self.parse_limit_value(kw) else {
                    self.skip_item();
                    return true;
                };
                let mut o = std::mem::take(if kw == "limit" { &mut q.limit } else { &mut q.offset });
                self.set_once(&mut o, v, loc, kw);
                if kw == "limit" {
                    q.limit = o;
                } else {
                    q.offset = o;
                }
            }
            "instance" | "instances" => {
                if !self.colon_after(kw, loc, Some("`instance: post`")) {
                    self.skip_item();
                    return true;
                }
                if self.cur().kind != Tok::Ident {
                    self.err(self.cur_loc(), format!("`{kw}:` names the row, as the `require` lines call it: `{kw}: post`"));
                    self.skip_item();
                    return true;
                }
                if q.instance.set {
                    self.err(loc, format!("a query has one `instance:` or `instances:` (it was said on line {})", q.instance.loc.line));
                }
                q.instance.put(self.cur().text.clone(), loc);
                q.instance_many = kw == "instances";
                self.next();
                // `instances: posts as post`: the row's own name.
                if self.cur().kind == Tok::Ident && self.cur().text == "as" {
                    let as_loc = self.cur_loc();
                    self.next();
                    if self.cur().kind != Tok::Ident {
                        self.err(self.cur_loc(), format!("`as` names one row, as the `require` lines and binds call it: `{kw}: {} as row`", q.instance.v));
                        self.skip_item();
                        return true;
                    }
                    q.instance_as.put(self.cur().text.clone(), as_loc);
                    self.next();
                }
            }
            "returning" => {
                // `returning "id, created_at"`: no colon, as `where "..."` has none.
                let at = loc;
                if self.cur().kind == Tok::Punct && self.cur().text == ":" {
                    self.err(self.cur_loc(), "`returning` takes no colon, as `where` and `set` do not: `returning \"id, created_at\"`");
                    self.next();
                }
                let Some(v) = self.string_value() else {
                    self.skip_item();
                    return true;
                };
                let cols = column_list(&v);
                if cols.is_empty() {
                    self.err(at, "`returning` names the columns a write hands back: `returning \"id, created_at\"`");
                    return true;
                }
                if q.returning.set {
                    self.err(at, format!("a query has one `returning` line (it was said on line {})", q.returning.loc.line));
                }
                q.returning.put(v, at);
                q.returning_cols = cols;
            }
            "conflict" => {
                if !self.colon_after(kw, loc, Some("`conflict: \"id\"`")) {
                    self.skip_item();
                    return true;
                }
                let Some(v) = self.string_value() else {
                    self.skip_item();
                    return true;
                };
                let cols = column_list(&v);
                if cols.is_empty() {
                    self.err(loc, "`conflict:` names the columns a conflict is looked for on: `conflict: \"a, b\"`");
                    return true;
                }
                let mut o = std::mem::take(&mut q.conflict);
                self.set_once(&mut o, v, loc, kw);
                q.conflict = o;
                q.conflict_cols = cols;
            }
            _ => return false,
        }
        true
    }

    // ---- a block ----

    /// The words a `returns: list` may be followed by on its line without being read as a
    /// value type (dilc review 2026-10-18).
    const BLOCK_KW: &'static [&'static str] = &[
        "allow",
        "boxed",
        "collation",
        "column",
        "conflict",
        "connection",
        "database",
        "ensure",
        "entity",
        "force",
        "function",
        "id",
        "instance",
        "instances",
        "into",
        "kind",
        "limit",
        "map",
        "offset",
        "order",
        "property",
        "query",
        "require",
        "returning",
        "returns",
        "set",
        "source",
        "sql",
        "table",
        "unchecked",
        "use",
        "version",
        "versions",
        "where",
    ];

    fn value_type(&mut self) -> Option<QColType> {
        if self.cur().kind != Tok::Ident {
            return None;
        }
        let t = match self.cur().text.as_str() {
            "int" => QColType::Int,
            "real" => QColType::Real,
            "string" => QColType::String,
            "bool" => QColType::Bool,
            "bytes" => QColType::Bytes,
            _ => return None,
        };
        self.next();
        Some(t)
    }

    fn parse_returns(&mut self, q: &mut QryQuery, kw: &str, loc: Loc) {
        if !self.colon_after(kw, loc, Some("`returns: scalar int`")) {
            self.skip_item();
            return;
        }
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "`returns:` is `list`, `one`, `exists`, `changes`, or `scalar` with a type");
            self.skip_item();
            return;
        }
        let shape = self.cur().text.clone();
        let sloc = self.cur_loc();
        self.next();
        let set_returns = |me: &mut Self, q: &mut QryQuery, r: QReturns| {
            let mut o = std::mem::take(&mut q.returns);
            me.set_once(&mut o, r as i32, loc, kw);
            q.returns = o;
        };
        // `list T[?]` and `map K -> V[?]`: `list` alone is still rows.
        if shape == "list"
            && let Some(t) = self.value_type()
        {
            q.values_type = t;
            q.values_optional = self.eat_punct("?");
            set_returns(self, q, QReturns::Values);
            return;
        }
        // A word after `list` on the same line that is not the next statement's keyword
        // was meant as a value type (dilc review 2026-10-18).
        if shape == "list" && self.cur().kind == Tok::Ident && self.cur().loc.line == sloc.line && !Self::BLOCK_KW.contains(&self.cur().text.as_str()) {
            let w = self.cur().text.clone();
            self.err(
                self.cur_loc(),
                format!("`returns: list {w}`: `{w}` is not a value type; `list` alone returns the rows, and `list int|real|string|bool|bytes` returns one column's values"),
            );
            self.skip_item();
            return;
        }
        if shape == "map" {
            let Some(k) = self.value_type() else {
                self.err(self.cur_loc(), "`returns: map` takes a key and a value type: `map string -> string`, the first two columns (int, real, string, bool or bytes)");
                self.skip_item();
                return;
            };
            q.values_key = k;
            if self.eat_punct("?") {
                self.err(sloc, "a map's key cannot be optional: a NULL key reads as the type's zero");
                self.skip_item();
                return;
            }
            let v = if self.eat_punct("->") { self.value_type() } else { None };
            let Some(v) = v else {
                self.err(self.cur_loc(), "`returns: map K -> V`: expected -> and the value's type (int, real, string, bool or bytes, with ? for one that may be NULL)");
                self.skip_item();
                return;
            };
            q.values_type = v;
            q.values_optional = self.eat_punct("?");
            set_returns(self, q, QReturns::Pairs);
            return;
        }
        if shape != "scalar" {
            let r = match shape.as_str() {
                "list" => QReturns::List,
                "one" => QReturns::One,
                "exists" => QReturns::Exists,
                "changes" => QReturns::Changes,
                "none" => QReturns::None,
                _ => {
                    self.err(
                        sloc,
                        format!(
                            "`{shape}` is not a result shape; `returns:` is `list`, `one`, `exists`, `changes`, `none`, `scalar int`, `scalar real`, `scalar string`, `scalar bool`, `list T` or `map K -> V`"
                        ),
                    );
                    self.skip_item();
                    return;
                }
            };
            set_returns(self, q, r);
            return;
        }
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "`scalar` takes a type: int, real, string or bool");
            self.skip_item();
            return;
        }
        let ty = self.cur().text.clone();
        let r = match ty.as_str() {
            "int" => QReturns::ScalarInt,
            "real" => QReturns::ScalarReal,
            "string" => QReturns::ScalarString,
            "bool" => QReturns::ScalarBool,
            _ => {
                self.err(self.cur_loc(), format!("\"{ty}\" is not a scalar type: int, real, string or bool"));
                self.skip_item();
                return;
            }
        };
        self.next();
        set_returns(self, q, r);
    }

    fn parse_body(&mut self, q: &mut QryQuery, mut nested: Option<&mut Vec<QryQuery>>, top: bool) {
        loop {
            self.eat_semis();
            if self.at_end() {
                self.err(q.loc, format!("unterminated block {}", q.name));
                return;
            }
            if self.eat_punct("}") {
                return;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), format!("expected a declaration inside {}", q.name));
                self.skip_item();
                continue;
            }
            let kw = self.cur().text.clone();
            let loc = self.cur_loc();

            // A block inside a block: `Name {`.
            if self.next_is_punct("{") && !starts_item(&kw) {
                match nested.as_deref_mut() {
                    Some(list) if top => {
                        let mut n = QryQuery { loc, name: kw, ..QryQuery::default() };
                        self.next();
                        self.next();
                        self.parse_body(&mut n, None, false);
                        list.push(n);
                    }
                    _ => {
                        self.err(loc, "blocks nest one level: a group holds queries, and a query holds no blocks");
                        self.next();
                        self.next();
                        self.skip_to_block_end();
                    }
                }
                continue;
            }
            self.next();

            match kw.as_str() {
                "into" => {
                    if !self.eat_ident("model") {
                        self.err(self.cur_loc(), "`into` takes `model \"<Rust expression>\"`: into model \"app::recent_posts()\" key \"id\"");
                        self.skip_item();
                        continue;
                    }
                    let Some(expr) = self.string_value() else {
                        self.skip_item();
                        continue;
                    };
                    if expr.trim_matches([' ', '\t']).is_empty() {
                        self.err(loc, "`into model` names the model as a Rust expression, and this one is empty");
                        continue;
                    }
                    let mut o = std::mem::take(&mut q.into_model);
                    self.set_once(&mut o, expr, loc, "into");
                    q.into_model = o;
                    if self.is_ident("key") {
                        let key_loc = self.cur_loc();
                        self.next();
                        let Some(key) = self.string_value() else {
                            self.skip_item();
                            continue;
                        };
                        if !qry_is_identifier(&key) {
                            self.err(key_loc, "`key` names a member of the row: `key \"id\"`");
                            continue;
                        }
                        q.model_key.put(key, key_loc);
                    }
                }
                "id" | "database" | "table" => {
                    let (example, what) = match kw.as_str() {
                        "id" => ("`id: getPosts`", "an id"),
                        "database" => ("`database: library`", "the id of a Database"),
                        _ => ("`table: \"posts\"`", "a table's name"),
                    };
                    if !self.colon_after(&kw, loc, Some(example)) {
                        self.skip_item();
                        continue;
                    }
                    let Some(v) = self.name_value(what) else {
                        self.skip_item();
                        continue;
                    };
                    let slot = match kw.as_str() {
                        "id" => &mut q.id,
                        "database" => &mut q.database,
                        _ => &mut q.table,
                    };
                    let mut o = std::mem::take(slot);
                    self.set_once(&mut o, v, loc, &kw);
                    match kw.as_str() {
                        "id" => q.id = o,
                        "database" => q.database = o,
                        _ => q.table = o,
                    }
                }
                "query" => {
                    if !self.colon_after(&kw, loc, Some("`query: \"SELECT ...\"`")) {
                        self.skip_item();
                        continue;
                    }
                    if self.cur().kind != Tok::String {
                        self.err(self.cur_loc(), "a query is a quoted string of SQL");
                        self.skip_item();
                        continue;
                    }
                    if self.backtick_sql("a query") {
                        self.skip_item();
                        continue;
                    }
                    let s = self.cur().clone();
                    let mut tmpl = QTemplate::new();
                    let ok = qry_parse_template(&s.text, s.loc, true, Some(self.d), &mut self.f, &mut tmpl, None, None);
                    let plain = unescape(&s.text);
                    self.next();
                    if q.sql_text.set {
                        self.err(loc, format!("`query:` is said twice in this block (it was said on line {})", q.sql_text.loc.line));
                    }
                    q.sql_text.put(plain, loc);
                    q.has_query = true;
                    q.tmpl = if ok { tmpl } else { Vec::new() };
                }
                "returns" => self.parse_returns(q, &kw, loc),
                "entity" => {
                    if !self.colon_after(&kw, loc, Some("`entity: native \"app::Post\"`")) {
                        self.skip_item();
                        continue;
                    }
                    if !self.eat_ident("native") {
                        self.err(self.cur_loc(), "`entity:` is `native \"app::Post\"`, the app's own class; leave it out and dilc writes a struct from the query's columns");
                        self.skip_item();
                        continue;
                    }
                    let Some(v) = self.string_value() else {
                        self.skip_item();
                        continue;
                    };
                    if v.is_empty() {
                        self.err(loc, "`entity: native` names a class");
                        continue;
                    }
                    // `boxed`: each row on the heap, as std::unique_ptr<T>.
                    let boxed = self.eat_ident("boxed");
                    let mut o = std::mem::take(&mut q.entity);
                    self.set_once(&mut o, v, loc, &kw);
                    q.entity = o;
                    q.entity_boxed = boxed;
                }
                "map" => self.parse_map(q, loc),
                _ if self.parse_generated(q, &kw, loc) => {}
                "unchecked" => {
                    if q.unchecked {
                        self.err(loc, "`unchecked` is said twice");
                    }
                    q.unchecked = true;
                    q.unchecked_loc = loc;
                }
                "use" => {
                    if self.cur().kind != Tok::Ident {
                        self.err(self.cur_loc(), "`use` names a block");
                        self.skip_item();
                        continue;
                    }
                    let mut u = QryUse { loc, name: self.cur().text.clone() };
                    self.next();
                    if self.is_punct(".") && self.peek(1).kind == Tok::Ident {
                        self.next();
                        u.name = format!("{}.{}", u.name, self.cur().text);
                        self.next();
                    }
                    q.uses.push(u);
                }
                "property" => {
                    self.i -= 1; // parse_property eats the keyword itself
                    self.parse_property(q);
                }
                "require" => {
                    self.i -= 1;
                    self.parse_require(q);
                }
                "boxed" => {
                    self.err(
                        loc,
                        "`boxed` goes after the class an entity names -- `entity: native \"app::Post\" boxed` -- and a query with no `entity:` fills a struct dilc writes, which is a plain value",
                    );
                    self.skip_item();
                }
                _ => {
                    self.err(
                        loc,
                        format!(
                            "`{kw}` is not something a query block declares (a block has `id:`, `database:`, `table:`, `query:` or `kind:`, `returns:`, `entity:`, `map`, `where`, `set`, `order:`, `limit:`, `offset:`, `instance:`, `conflict:`, `unchecked`, `use`, `property` and `require`)"
                        ),
                    );
                    self.skip_item();
                }
            }
        }
    }

    // ---- Database ----

    fn parse_migration(&mut self, db: &mut QryDatabase) {
        let mut m = QryMigration { loc: self.cur_loc(), ..QryMigration::default() };
        self.next(); // Migration
        if !self.eat_punct("{") {
            self.err(m.loc, "expected { after Migration");
            self.skip_item();
            return;
        }
        let (mut has_version, mut has_sql) = (false, false);
        loop {
            self.eat_semis();
            if self.at_end() {
                self.err(m.loc, "unterminated Migration");
                return;
            }
            if self.eat_punct("}") {
                break;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "a Migration holds `version:`, `sql:` and `ensure column` lines");
                self.next();
                continue;
            }
            let kw = self.cur().text.clone();
            let loc = self.cur_loc();
            if kw == "ensure" {
                if has_sql {
                    self.err(loc, "an `ensure column` goes before the migration's `sql:`: it runs first, so the sql can use the column");
                }
                if let Some(e) = self.parse_ensure() {
                    m.ensures.push(e);
                }
                continue;
            }
            self.next();
            if !self.eat_punct(":") {
                self.err(loc, format!("a Migration's `{kw}` is written `{kw}: value`"));
                continue;
            }
            if kw == "version" {
                if self.cur().kind != Tok::Number || !self.cur().is_int || self.cur().num < 1.0 {
                    self.err(self.cur_loc(), "a migration's version is a whole number from 1");
                    self.next();
                    continue;
                }
                if has_version {
                    self.err(loc, "a Migration has one version");
                }
                let Some(v) = qry_whole_number(self.cur(), false) else {
                    self.err(self.cur_loc(), "a migration's version is a whole number a 64-bit int can hold");
                    self.next();
                    continue;
                };
                m.version = v;
                has_version = true;
                self.next();
            } else if kw == "sql" {
                if self.cur().kind != Tok::String {
                    self.err(self.cur_loc(), "a migration's `sql:` is a quoted string");
                    self.next();
                    continue;
                }
                if has_sql {
                    self.err(loc, "a Migration has one `sql:`");
                }
                m.sql = unescape(&self.cur().text);
                has_sql = true;
                self.next();
            } else {
                self.err(loc, format!("a Migration holds `version:`, `sql:` and `ensure column` lines, not `{kw}`"));
            }
        }
        if !has_version {
            self.err(m.loc, "a Migration needs a `version:`");
        }
        if !has_sql && m.ensures.is_empty() {
            self.err(m.loc, "a Migration needs its `sql:` (or `ensure column` lines)");
        }
        if has_version && (has_sql || !m.ensures.is_empty()) {
            db.migrations.push(m);
        }
    }

    /// `ensure column table.column "decl"`, the cursor on `ensure`.
    fn parse_ensure(&mut self) -> Option<QryEnsureColumn> {
        let mut e = QryEnsureColumn { loc: self.cur_loc(), ..QryEnsureColumn::default() };
        self.next(); // ensure
        if !self.eat_ident("column") {
            self.err(self.cur_loc(), "`ensure` is written `ensure column table.column \"TEXT DEFAULT ''\"`");
            self.skip_item();
            return None;
        }
        if self.cur().kind != Tok::Ident || self.peek(1).kind != Tok::Punct || self.peek(1).text != "." || self.peek(2).kind != Tok::Ident {
            self.err(self.cur_loc(), "`ensure column` names the column as table.column");
            self.skip_item();
            return None;
        }
        e.table = self.cur().text.clone();
        self.next();
        self.next(); // .
        e.column = self.cur().text.clone();
        self.next();
        if self.cur().kind != Tok::String {
            self.err(
                self.cur_loc(),
                format!(
                    "after `ensure column {}.{}` comes its declaration, quoted: what ALTER TABLE ... ADD COLUMN {} is given, such as \"REAL DEFAULT 0\"",
                    e.table, e.column, e.column
                ),
            );
            self.skip_item();
            return None;
        }
        e.decl = unescape(&self.cur().text);
        self.next();
        Some(e)
    }

    /// `Baseline { version: N; sql: "..."; allow extra column t.c }`.
    fn parse_baseline(&mut self, db: &mut QryDatabase) {
        let mut b = QryBaseline { loc: self.cur_loc(), ..QryBaseline::default() };
        self.next(); // Baseline
        if !self.eat_punct("{") {
            self.err(b.loc, "expected { after Baseline");
            self.skip_item();
            return;
        }
        let (mut has_version, mut has_sql) = (false, false);
        loop {
            self.eat_semis();
            if self.at_end() {
                self.err(b.loc, "unterminated Baseline");
                return;
            }
            if self.eat_punct("}") {
                break;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "a Baseline holds `version:`, `sql:` and `allow extra` lines");
                self.next();
                continue;
            }
            let kw = self.cur().text.clone();
            let loc = self.cur_loc();
            if kw == "allow" {
                if let Some(a) = self.parse_allow() {
                    b.allows.push(a);
                }
                continue;
            }
            if kw == "ensure" {
                self.err(loc, "`ensure column` belongs in a Migration: a Baseline makes an empty file, which has no columns to look for");
                self.skip_item();
                continue;
            }
            self.next();
            if !self.eat_punct(":") {
                self.err(loc, format!("a Baseline's `{kw}` is written `{kw}: value`"));
                continue;
            }
            if kw == "version" {
                if self.cur().kind != Tok::Number || !self.cur().is_int || self.cur().num < 1.0 {
                    self.err(self.cur_loc(), "a Baseline's version is a whole number from 1: the migration it stands for");
                    self.next();
                    continue;
                }
                if has_version {
                    self.err(loc, "a Baseline has one version");
                }
                let Some(v) = qry_whole_number(self.cur(), false) else {
                    self.err(self.cur_loc(), "a Baseline's version is a whole number a 64-bit int can hold");
                    self.next();
                    continue;
                };
                b.version = v;
                has_version = true;
                self.next();
            } else if kw == "sql" {
                if self.cur().kind != Tok::String {
                    self.err(self.cur_loc(), "a Baseline's `sql:` is a quoted string");
                    self.next();
                    continue;
                }
                if has_sql {
                    self.err(loc, "a Baseline has one `sql:`");
                }
                b.sql = unescape(&self.cur().text);
                has_sql = true;
                self.next();
            } else {
                self.err(loc, format!("a Baseline holds `version:`, `sql:` and `allow extra` lines, not `{kw}`"));
            }
        }
        if !has_version {
            self.err(b.loc, "a Baseline needs a `version:`, the migration whose schema it makes");
        }
        if !has_sql {
            self.err(b.loc, "a Baseline needs its `sql:`");
        }
        if db.has_baseline {
            self.err(b.loc, format!("a Database has one Baseline (the other is on line {})", db.baseline.loc.line));
        } else if has_version && has_sql {
            db.baseline = b;
            db.has_baseline = true;
        }
    }

    /// `allow extra column t.c` / `allow extra index name` / `allow extra table t`.
    fn parse_allow(&mut self) -> Option<QryAllow> {
        let mut a = QryAllow { loc: self.cur_loc(), ..QryAllow::default() };
        self.next(); // allow
        const FORM: &str = "`allow` is written `allow extra column table.column`, `allow extra index name` or `allow extra table name`: something the migrated chain has and the Baseline does not";
        if !self.eat_ident("extra") || self.cur().kind != Tok::Ident {
            self.err(a.loc, FORM);
            self.skip_item();
            return None;
        }
        let what = self.cur().text.clone();
        self.next();
        if self.cur().kind != Tok::Ident {
            self.err(a.loc, FORM);
            self.skip_item();
            return None;
        }
        match what.as_str() {
            "column" => {
                if self.peek(1).kind != Tok::Punct || self.peek(1).text != "." || self.peek(2).kind != Tok::Ident {
                    self.err(self.cur_loc(), "`allow extra column` names the column as table.column");
                    self.skip_item();
                    return None;
                }
                a.kind = QryAllowKind::Column;
                a.table = self.cur().text.clone();
                self.next();
                self.next(); // .
                a.name = self.cur().text.clone();
                self.next();
                Some(a)
            }
            "index" | "table" => {
                if what == "index" {
                    a.kind = QryAllowKind::Index;
                    a.name = self.cur().text.clone();
                } else {
                    a.kind = QryAllowKind::Table;
                    a.table = self.cur().text.clone();
                }
                self.next();
                Some(a)
            }
            _ => {
                self.err(a.loc, FORM);
                self.skip_item();
                None
            }
        }
    }

    fn column_type(&mut self) -> Option<QColType> {
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "expected a column type: int, real, string, bool or bytes");
            return None;
        }
        let t = match self.cur().text.as_str() {
            "int" => QColType::Int,
            "real" => QColType::Real,
            "string" => QColType::String,
            "bool" => QColType::Bool,
            "bytes" => QColType::Bytes,
            s => {
                let m = format!("\"{s}\" is not a column type: int, real, string, bool or bytes");
                self.err(self.cur_loc(), m);
                return None;
            }
        };
        self.next();
        Some(t)
    }

    /// An identifier or a quoted name.
    fn ident_or_string(&self) -> String {
        if self.cur().kind == Tok::String { unescape(&self.cur().text) } else { self.cur().text.clone() }
    }

    fn parse_table(&mut self, db: &mut QryDatabase) {
        let mut t = QryTable { loc: self.cur_loc(), ..QryTable::default() };
        self.next(); // table
        if self.cur().kind != Tok::Ident && self.cur().kind != Tok::String {
            self.err(self.cur_loc(), "expected the table's name");
            self.skip_to_block_end();
            return;
        }
        t.name = self.ident_or_string();
        self.next();
        if !self.eat_punct("{") {
            self.err(t.loc, format!("expected {{ after table {}", t.name));
            self.skip_to_block_end();
            return;
        }
        loop {
            self.eat_semis();
            if self.at_end() {
                self.err(t.loc, format!("unterminated table {}", t.name));
                return;
            }
            if self.eat_punct("}") {
                break;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "a table holds `column` lines, `source:`, `force` and `unchecked`");
                self.skip_item();
                continue;
            }
            let kw = self.cur().text.clone();
            let loc = self.cur_loc();
            self.next();
            match kw.as_str() {
                "force" => {
                    t.force = true;
                    t.force_loc = loc;
                }
                "unchecked" => {
                    t.unchecked = true;
                    t.unchecked_loc = loc;
                }
                "source" => {
                    if !self.colon_after(&kw, loc, Some("`source: \"schema/app.db\"`")) {
                        self.skip_item();
                        continue;
                    }
                    let Some(v) = self.string_value() else {
                        self.skip_item();
                        continue;
                    };
                    let mut o = std::mem::take(&mut t.source);
                    self.set_once(&mut o, v, loc, &kw);
                    t.source = o;
                }
                "column" => {
                    let mut c = QryColumn { loc, ..QryColumn::default() };
                    let Some(ty) = self.column_type() else {
                        self.skip_item();
                        continue;
                    };
                    c.ty = ty;
                    if self.cur().kind != Tok::Ident && self.cur().kind != Tok::String {
                        self.err(self.cur_loc(), "expected the column's name");
                        self.skip_item();
                        continue;
                    }
                    c.name = self.ident_or_string();
                    c.loc = self.cur_loc();
                    self.next();
                    loop {
                        let attr = if self.is_ident("key") {
                            &mut c.key
                        } else if self.is_ident("null") {
                            &mut c.null
                        } else if self.is_ident("default") {
                            &mut c.has_default
                        } else if self.is_ident("readonly") {
                            &mut c.readonly
                        } else if self.is_ident("unique") && !self.next_is_punct("(") {
                            // `unique (a, b)` is a line
                            &mut c.unique
                        } else {
                            break;
                        };
                        let twice = *attr;
                        *attr = true;
                        if twice {
                            let m = format!("`{}` is said twice on column {}", self.cur().text, c.name);
                            self.err(self.cur_loc(), m);
                        }
                        self.next();
                    }
                    t.columns.push(c);
                }
                "unique" => {
                    // `unique (a, b)`: a UNIQUE index over those columns (dilc review
                    // 2026-10-19).
                    let mut u = QryUnique { loc, ..QryUnique::default() };
                    if !self.eat_punct("(") {
                        self.err(loc, "`unique` in a table is `unique (a, b)`: the columns of a UNIQUE index (one column says `unique` on its `column` line)");
                        self.skip_item();
                        continue;
                    }
                    let mut ok = true;
                    loop {
                        if self.cur().kind != Tok::Ident && self.cur().kind != Tok::String {
                            self.err(self.cur_loc(), "`unique (a, b)` names columns of the table");
                            ok = false;
                            break;
                        }
                        u.columns.push(self.ident_or_string());
                        self.next();
                        if self.eat_punct(",") {
                            continue;
                        }
                        if self.eat_punct(")") {
                            break;
                        }
                        self.err(self.cur_loc(), "expected , or ) in `unique (a, b)`");
                        ok = false;
                        break;
                    }
                    if !ok {
                        self.skip_item();
                        continue;
                    }
                    t.uniques.push(u);
                }
                _ => {
                    self.err(loc, format!("`{kw}` is not something a table declares (`column`, `unique`, `source:`, `force`, `unchecked`)"));
                    self.skip_item();
                }
            }
        }
        db.tables.push(t);
    }

    fn parse_database(&mut self, db: &mut QryDatabase) {
        loop {
            self.eat_semis();
            if self.at_end() {
                self.err(db.loc, "unterminated Database");
                return;
            }
            if self.eat_punct("}") {
                return;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "expected a declaration inside Database");
                self.skip_item();
                continue;
            }
            let kw = self.cur().text.clone();
            let loc = self.cur_loc();
            if kw == "Migration" && self.next_is_punct("{") {
                self.parse_migration(db);
                continue;
            }
            if kw == "Baseline" && self.next_is_punct("{") {
                self.parse_baseline(db);
                continue;
            }
            if kw == "table" {
                self.parse_table(db);
                continue;
            }
            self.next();
            match kw.as_str() {
                "id" => {
                    if !self.colon_after(&kw, loc, Some("`id: library`")) {
                        self.skip_item();
                        continue;
                    }
                    let Some(v) = self.name_value("an id") else {
                        self.skip_item();
                        continue;
                    };
                    if db.has_id {
                        self.err(loc, "a Database has one id");
                    }
                    db.id = v;
                    db.id_loc = loc;
                    db.has_id = true;
                }
                "connection" => {
                    if !self.colon_after(&kw, loc, Some("`connection: per_thread`")) {
                        self.skip_item();
                        continue;
                    }
                    if self.cur().kind != Tok::Ident || (self.cur().text != "per_thread" && self.cur().text != "app") {
                        self.err(self.cur_loc(), "`connection:` is `app` (the default: run(db) takes the app's connection) or `per_thread`");
                        self.skip_item();
                        continue;
                    }
                    let v = self.cur().text.clone();
                    let mut o = std::mem::take(&mut db.connection);
                    self.set_once(&mut o, v, loc, &kw);
                    db.connection = o;
                    self.next();
                }
                "source" => {
                    if !self.colon_after(&kw, loc, Some("`source: \"schema/app.db\"`")) {
                        self.skip_item();
                        continue;
                    }
                    let Some(v) = self.string_value() else {
                        self.skip_item();
                        continue;
                    };
                    let mut o = std::mem::take(&mut db.source);
                    self.set_once(&mut o, v, loc, &kw);
                    db.source = o;
                }
                "versions" => {
                    if !self.colon_after(&kw, loc, Some("`versions: table \"dil_schema\"`")) {
                        self.skip_item();
                        continue;
                    }
                    if !self.eat_ident("table") {
                        self.err(
                            self.cur_loc(),
                            "`versions:` is `table \"name\"` (DIL's own table), or `table \"name\" column \"version\"` (the app's, read as its MAX); leave it out to keep the version in PRAGMA user_version",
                        );
                        self.skip_item();
                        continue;
                    }
                    let Some(v) = self.string_value() else {
                        self.skip_item();
                        continue;
                    };
                    let mut o = std::mem::take(&mut db.versions_table);
                    self.set_once(&mut o, v, loc, &kw);
                    db.versions_table = o;
                    // `column "version"`: the table is the app's, the version its MAX.
                    if self.is_ident("column") {
                        let cloc = self.cur_loc();
                        self.next();
                        let Some(c) = self.string_value() else {
                            self.skip_item();
                            continue;
                        };
                        db.versions_column.put(c, cloc);
                    }
                }
                "function" => {
                    let mut func = QryFunction { loc, ..QryFunction::default() };
                    if self.cur().kind != Tok::Ident {
                        self.err(self.cur_loc(), "expected the function's name: function name(2)");
                        self.skip_item();
                        continue;
                    }
                    func.name = self.cur().text.clone();
                    self.next();
                    if !self.eat_punct("(") {
                        self.err(self.cur_loc(), "a function is written function name(2): its number of arguments, or * for any");
                        self.skip_item();
                        continue;
                    }
                    if self.eat_punct("*") {
                        func.nargs = -1;
                    } else if self.cur().kind == Tok::Number && self.cur().is_int {
                        // SQLite takes at most 127 arguments (dilc review 2026-10-19).
                        if self.cur().num > 127.0 || self.cur().unit != Unit::None {
                            self.err(self.cur_loc(), "a function takes 0 to 127 arguments, or * for any");
                            self.skip_item();
                            continue;
                        }
                        func.nargs = self.cur().num as i32;
                        self.next();
                    } else {
                        self.err(self.cur_loc(), "the number of arguments, or * for any");
                        self.skip_item();
                        continue;
                    }
                    if !self.eat_punct(")") {
                        self.err(self.cur_loc(), "expected ) after the number of arguments");
                        self.skip_item();
                        continue;
                    }
                    db.functions.push(func);
                }
                "collation" => {
                    if self.cur().kind != Tok::Ident {
                        self.err(self.cur_loc(), "expected the collation's name");
                        self.skip_item();
                        continue;
                    }
                    db.collations.push(QryCollation { loc, name: self.cur().text.clone() });
                    self.next();
                }
                _ => {
                    self.err(
                        loc,
                        format!("`{kw}` is not something a Database declares (`id:`, `connection:`, `source:`, `versions:`, `Migration`, `Baseline`, `table`, `function`, `collation`)"),
                    );
                    self.skip_item();
                }
            }
        }
    }

    fn run(&mut self) {
        loop {
            self.eat_semis();
            if self.at_end() {
                break;
            }
            if self.is_ident("native") && self.peek(1).kind == Tok::Raw {
                self.next();
                let text = self.cur().text.clone();
                self.f.natives.push(NativeBlock { line: self.cur().loc.line, text: text.clone() });
                if !self.f.native.is_empty() {
                    self.f.native.push('\n');
                }
                self.f.native += &text;
                self.next();
                continue;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "a .qry is a list of blocks; expected a block name");
                self.next();
                continue;
            }
            if self.is_ident("enum") {
                self.parse_enum();
                continue;
            }
            if self.is_ident("Database") && self.next_is_punct("{") {
                let loc = self.cur_loc();
                self.next();
                self.next();
                let mut db = QryDatabase { loc, ..QryDatabase::default() };
                self.parse_database(&mut db);
                self.f.databases.push(db);
                continue;
            }
            let mut q = QryQuery { loc: self.cur_loc(), name: self.cur().text.clone(), ..QryQuery::default() };
            self.next();
            if !self.eat_punct("{") {
                self.err(q.loc, format!("expected {{ after the block name {}", q.name));
                self.skip_to_block_end();
                continue;
            }
            let mut nested = Vec::new();
            self.parse_body(&mut q, Some(&mut nested), true);
            if nested.is_empty() {
                self.f.queries.push(q);
                continue;
            }
            // A group: a namespace, and defaults for what is inside it.
            let g = QryGroup { loc: q.loc, name: q.name.clone(), database: q.database.clone(), table: q.table.clone(), entity: q.entity.clone(), entity_boxed: q.entity_boxed };
            if !q.uses.is_empty()
                || !q.props.is_empty()
                || !q.requires.is_empty()
                || !q.maps.is_empty()
                || q.id.set
                || q.sql_text.set
                || q.returns.set
                || q.unchecked
                || q.kind.set
                || !q.wheres.is_empty()
                || !q.sets.is_empty()
                || q.where_all
                || q.order.set
                || q.limit.set
                || q.offset.set
                || q.instance.set
                || q.conflict.set
                // `returning` and `into model` used to slip through (dilc review 2026-10-18).
                || q.returning.set
                || q.into_model.set
            {
                self.err(
                    q.loc,
                    format!(
                        "{} holds blocks, so it is a group, and a group carries defaults only (`table:`, `database:` and `entity:`); put what queries share in a block of its own and `use` it",
                        q.name
                    ),
                );
            }
            for mut n in nested {
                n.group = q.name.clone();
                self.f.queries.push(n);
            }
            self.f.groups.push(g);
        }
    }
}

/// Parses a .qry's tokens (lexed with multiline strings).
pub fn qry_parse(toks: &[Token], d: &mut Diags) -> QryFile {
    let mut p = Parser { t: toks, i: 0, d, f: QryFile::default() };
    p.run();
    p.f
}
