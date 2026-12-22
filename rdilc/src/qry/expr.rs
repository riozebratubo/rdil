//! The expressions of a .qry, and the SQL text with holes in it (dil_qry_expr.cpp).
//!
//! A `require` condition and a `{{ }}` hole are written in a small expression language of
//! their own -- literals, properties, `Enum.Value`, `x.length`, the arithmetic and
//! comparison operators, `and`/`or`/`not` beside `&&`/`||`/`!`, and `a ? b : c`.
//! Everything that reads a hole or a condition lives here so those readings cannot
//! disagree. qry_cxx_value()/qry_cxx_cond() (C++ for a value) are the emitter's, R3's.

use super::ast::*;
use crate::ast::Unit;
use crate::diag::{Diags, Loc};
use crate::lexer::{LexOptions, Tok, Token, lex};
use crate::sema::cfmt::format_g_prec;
use crate::sema::did_you_mean::did_you_mean;
use std::collections::HashSet;
use std::rc::Rc;

pub fn qtype_name(t: QType) -> &'static str {
    match t {
        QType::Int => "int",
        QType::Real => "real",
        QType::Bool => "bool",
        QType::String => "string",
        QType::IntList => "list<int>",
        QType::RealList => "list<real>",
        QType::StringList => "list<string>",
        QType::Enum => "enum",
    }
}

pub fn qtype_is_list(t: QType) -> bool {
    matches!(t, QType::IntList | QType::RealList | QType::StringList)
}

/// IntList -> Int, ...
pub fn qtype_elem(t: QType) -> QType {
    match t {
        QType::IntList => QType::Int,
        QType::RealList => QType::Real,
        QType::StringList => QType::String,
        other => other,
    }
}

fn is_word_op(t: &Token, w: &str) -> bool {
    t.kind == Tok::Ident && t.text == w
}

/// A string's escapes, for a string that is only ever compared: the same meanings a
/// fragment gives them, without the braces being special.
pub fn unescape_plain(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(n) = it.next() else {
            out.push(c);
            break;
        };
        match n {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push('\0'),
            '\\' | '"' | '\'' | '{' | '}' => out.push(n),
            // the SQL's own backslash: it stays (dilc review 2026-10-19)
            _ => {
                out.push('\\');
                out.push(n);
            }
        }
    }
    out
}

/// Where byte `at` of a string body is, given where the string token opened (its quote is
/// at `base`, the body starts one column on).
pub fn loc_at(base: Loc, raw: &str, at: usize) -> Loc {
    let mut l = base;
    l.col += 1;
    for &c in raw.as_bytes().iter().take(at) {
        if c == b'\n' {
            l.line += 1;
            l.col = 1;
        } else {
            l.col += 1;
        }
    }
    l
}

fn escape_for_dump(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            c => out.push(c),
        }
    }
    out
}

// ---- the expression parser ----

struct ExprParser<'a> {
    t: &'a [Token],
    i: usize,
    d: &'a mut Diags,
    f: &'a mut QryFile,
    failed: bool,
    ternary_depth: i32,
}

type P = Option<QExprPtr>;

fn make(k: QExprKind, loc: Loc) -> QExpr {
    QExpr { kind: k, loc, ..QExpr::default() }
}

fn binary(op: &str, loc: Loc, l: QExprPtr, r: QExprPtr) -> QExprPtr {
    let mut e = make(QExprKind::Binary, loc);
    e.text = op.into();
    e.a = Some(l);
    e.b2 = Some(r);
    Rc::new(e)
}

impl ExprParser<'_> {
    fn cur(&self) -> &Token {
        &self.t[self.i.min(self.t.len() - 1)]
    }
    fn next(&mut self) {
        if self.i + 1 < self.t.len() {
            self.i += 1;
        }
    }
    fn is_punct(&self, s: &str) -> bool {
        self.cur().kind == Tok::Punct && self.cur().text == s
    }
    fn err(&mut self, loc: Loc, m: impl Into<String>) {
        if !self.failed {
            self.d.error(loc, m);
        }
        self.failed = true;
    }

    fn run(&mut self) -> P {
        let e = self.ternary();
        if self.failed { None } else { e }
    }

    fn ternary(&mut self) -> P {
        let c = self.or_expr()?;
        if !self.is_punct("?") {
            return Some(c);
        }
        let loc = self.cur().loc;
        // A cap on nesting: each level is a level of generated C++ (dilc review 2026-10-19).
        self.ternary_depth += 1;
        if self.ternary_depth > 64 {
            self.err(loc, "`? :` nests more than 64 deep here; split the choice into properties set from Rust");
            return None;
        }
        self.next();
        let a = self.ternary()?;
        if !self.is_punct(":") {
            // `'it''s'`: SQL's doubled quote reads as two fragments here.
            if self.cur().kind == Tok::String && self.i > 0 && self.t[self.i - 1].kind == Tok::String {
                self.err(self.cur().loc, "two quoted fragments side by side: an SQL quote inside a '...' fragment is written \\' (`'it\\'s'`), not doubled");
            } else {
                self.err(self.cur().loc, "a `? :` needs its `:` (a ? b : c)");
            }
            return None;
        }
        self.next();
        let b = self.ternary()?;
        self.ternary_depth -= 1;
        let mut e = make(QExprKind::Ternary, loc);
        e.a = Some(c);
        e.b2 = Some(a);
        e.c = Some(b);
        Some(Rc::new(e))
    }

    fn or_expr(&mut self) -> P {
        let mut l = self.and_expr()?;
        while self.is_punct("||") || is_word_op(self.cur(), "or") {
            let loc = self.cur().loc;
            self.next();
            let r = self.and_expr()?;
            l = binary("||", loc, l, r);
        }
        Some(l)
    }

    fn and_expr(&mut self) -> P {
        let mut l = self.cmp_expr()?;
        while self.is_punct("&&") || is_word_op(self.cur(), "and") {
            let loc = self.cur().loc;
            self.next();
            let r = self.cmp_expr()?;
            l = binary("&&", loc, l, r);
        }
        Some(l)
    }

    fn cmp_expr(&mut self) -> P {
        let l = self.add_expr()?;
        for op in ["==", "!=", "<=", ">=", "<", ">"] {
            if self.is_punct(op) {
                let loc = self.cur().loc;
                self.next();
                let r = self.add_expr()?;
                // No chains: `a < b < c` is a comparison of a bool with c.
                return Some(binary(op, loc, l, r));
            }
        }
        Some(l)
    }

    fn add_expr(&mut self) -> P {
        let mut l = self.mul_expr()?;
        while self.is_punct("+") || self.is_punct("-") {
            let op = if self.is_punct("+") { "+" } else { "-" };
            let loc = self.cur().loc;
            self.next();
            let r = self.mul_expr()?;
            l = binary(op, loc, l, r);
        }
        Some(l)
    }

    fn mul_expr(&mut self) -> P {
        let mut l = self.unary()?;
        while self.is_punct("*") || self.is_punct("/") || self.is_punct("%") {
            let op = if self.is_punct("*") {
                "*"
            } else if self.is_punct("/") {
                "/"
            } else {
                "%"
            };
            let loc = self.cur().loc;
            self.next();
            let r = self.unary()?;
            l = binary(op, loc, l, r);
        }
        Some(l)
    }

    fn unary(&mut self) -> P {
        if self.is_punct("!") || is_word_op(self.cur(), "not") {
            let loc = self.cur().loc;
            self.next();
            let a = self.unary()?;
            let mut e = make(QExprKind::Unary, loc);
            e.text = "!".into();
            e.a = Some(a);
            return Some(Rc::new(e));
        }
        if self.is_punct("-") {
            let loc = self.cur().loc;
            self.next();
            // `-9223372036854775808`: the digits read with their sign.
            if self.cur().kind == Tok::Number && self.cur().is_int && self.cur().unit == Unit::None {
                let mut e = make(QExprKind::Int, self.cur().loc);
                match qry_whole_number(self.cur(), true) {
                    Some(v) => e.i = v,
                    None => {
                        self.err(self.cur().loc, "a whole number here is one a 64-bit int can hold");
                        return None;
                    }
                }
                e.r = -self.cur().num;
                self.next();
                return Some(Rc::new(e));
            }
            let mut a = self.unary()?;
            if a.kind == QExprKind::Int && a.i != i64::MIN {
                let x = Rc::make_mut(&mut a);
                x.i = -x.i;
                return Some(a);
            }
            if a.kind == QExprKind::Real {
                let x = Rc::make_mut(&mut a);
                x.r = -x.r;
                return Some(a);
            }
            let mut e = make(QExprKind::Unary, loc);
            e.text = "-".into();
            e.a = Some(a);
            return Some(Rc::new(e));
        }
        self.primary()
    }

    fn primary(&mut self) -> P {
        let t = self.cur().clone();
        if t.kind == Tok::Number {
            if t.unit != Unit::None {
                self.err(t.loc, "a number in a .qry expression has no unit");
                return None;
            }
            let mut e = make(if t.is_int { QExprKind::Int } else { QExprKind::Real }, t.loc);
            if t.is_int {
                match qry_whole_number(&t, false) {
                    Some(v) => e.i = v,
                    None => {
                        self.err(t.loc, "a whole number here is one a 64-bit int can hold");
                        return None;
                    }
                }
            }
            e.r = t.num;
            self.next();
            return Some(Rc::new(e));
        }
        if t.kind == Tok::String {
            let mut e = make(QExprKind::Str, t.loc);
            e.text = t.text.clone();
            let mut why = String::new();
            let mut at = Loc::default();
            qry_parse_template(&t.text, t.loc, false, None, self.f, &mut e.frag, Some(&mut why), Some(&mut at));
            e.frag_error = why;
            e.frag_error_loc = at;
            self.next();
            return Some(Rc::new(e));
        }
        if self.is_punct("(") {
            self.next();
            let e = self.ternary()?;
            if !self.is_punct(")") {
                self.err(self.cur().loc, "expected ) to close the parenthesis");
                return None;
            }
            self.next();
            return Some(e);
        }
        if t.kind == Tok::Ident {
            let (loc, name) = (t.loc, t.text.clone());
            if name == "true" || name == "false" {
                let mut e = make(QExprKind::Bool, loc);
                e.b = name == "true";
                self.next();
                return Some(Rc::new(e));
            }
            if name == "null" {
                self.next();
                return Some(Rc::new(make(QExprKind::Null, loc)));
            }
            if name == "and" || name == "or" || name == "not" {
                self.err(loc, format!("`{name}` is an operator here, and needs something on each side"));
                return None;
            }
            self.next();
            if self.is_punct(".") {
                self.next();
                if self.cur().kind != Tok::Ident {
                    self.err(self.cur().loc, "expected a name after the dot");
                    return None;
                }
                let mut e = make(QExprKind::Member, loc);
                e.text = name;
                e.member = self.cur().text.clone();
                self.next();
                return Some(Rc::new(e));
            }
            let mut e = make(QExprKind::Name, loc);
            e.text = name;
            return Some(Rc::new(e));
        }
        if t.kind == Tok::End {
            self.err(t.loc, "the expression ends where a value was expected");
        } else {
            self.err(t.loc, "expected a value: a property, a number, a string, true, false or null");
        }
        None
    }
}

/// How deep an expression's tree goes (parentheses add nothing).
fn expr_depth(e: &QExpr) -> i32 {
    [&e.a, &e.b2, &e.c].into_iter().flatten().map(|p| expr_depth(p)).max().unwrap_or(0) + 1
}

const MAX_EXPR_DEPTH: i32 = 128;

/// Parses the expression in toks[from..]; returns it and one past its last token. None
/// (with a diagnostic) when it does not read.
pub fn qry_parse_expr(toks: &[Token], from: usize, d: &mut Diags, f: &mut QryFile) -> (P, usize) {
    let mut p = ExprParser { t: toks, i: from, d, f, failed: false, ternary_depth: 0 };
    let e = p.run();
    let to = p.i;
    // Each level is a level of generated C++ (dilc review 2026-10-19).
    if let Some(x) = &e
        && expr_depth(x) > MAX_EXPR_DEPTH
    {
        d.error(
            x.loc,
            format!("this expression nests more than {MAX_EXPR_DEPTH} operators deep, which the generated code cannot hold; split it, or compute the value in Rust and set a property"),
        );
        return (None, to);
    }
    (e, to)
}

// ---- SQL text with holes ----

/// The end of the `{{ ... }}` that starts at raw[open]: the offset of its closing "}}", or
/// None. A `}}` inside a quoted fragment does not close it.
fn find_hole_end(raw: &[u8], open: usize) -> Option<usize> {
    let mut i = open + 2;
    while i < raw.len() {
        let c = raw[i];
        // A quoted fragment: '...', "..." or \"...\" (whichever delimiter opened it
        // closes it).
        let esc_dq = c == b'\\' && i + 1 < raw.len() && raw[i + 1] == b'"';
        let esc_sq = c == b'\\' && i + 1 < raw.len() && raw[i + 1] == b'\'';
        if c == b'\'' || c == b'"' || esc_dq || esc_sq {
            let q = if esc_dq {
                b'"'
            } else if esc_sq {
                b'\''
            } else {
                c
            };
            let escd = esc_dq || esc_sq;
            i += if escd { 2 } else { 1 };
            let mut closed = false;
            while i < raw.len() {
                if raw[i] == b'\\' && i + 1 < raw.len() {
                    // `\"` closes a `\"` fragment, and `\'` a `\'` one; anywhere else a
                    // backslash takes the next character with it.
                    let ends = escd && raw[i + 1] == q;
                    i += 2;
                    if ends {
                        closed = true;
                        break;
                    }
                    continue;
                }
                if !escd && raw[i] == q {
                    i += 1;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return None; // never closed
            }
            continue;
        }
        if c == b'}' && i + 1 < raw.len() && raw[i + 1] == b'}' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// The hole's text with its fragment delimiters spelled the way the lexer reads a string:
/// `\"x\"` and `\'x\'` become "x" and 'x'. `at[k]` is where out[k] came from in `s`.
fn normalize_hole(s: &[u8], at: &mut Vec<usize>) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    at.clear();
    let put = |out: &mut Vec<u8>, at: &mut Vec<usize>, ch: u8, from: usize| {
        out.push(ch);
        at.push(from);
    };
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let esc_dq = c == b'\\' && i + 1 < s.len() && s[i + 1] == b'"';
        let esc_sq = c == b'\\' && i + 1 < s.len() && s[i + 1] == b'\'';
        if esc_dq || esc_sq {
            let q = if esc_dq { b'"' } else { b'\'' };
            put(&mut out, at, q, i);
            i += 2;
            while i < s.len() {
                if s[i] == b'\\' && i + 1 < s.len() {
                    if s[i + 1] == q {
                        put(&mut out, at, q, i);
                        i += 2;
                        break;
                    }
                    put(&mut out, at, s[i], i);
                    put(&mut out, at, s[i + 1], i + 1);
                    i += 2;
                    continue;
                }
                put(&mut out, at, s[i], i);
                i += 1;
            }
            continue;
        }
        if c == b'\'' || c == b'"' {
            put(&mut out, at, c, i);
            i += 1;
            while i < s.len() {
                if s[i] == b'\\' && i + 1 < s.len() {
                    put(&mut out, at, s[i], i);
                    put(&mut out, at, s[i + 1], i + 1);
                    i += 2;
                    continue;
                }
                put(&mut out, at, s[i], i);
                let was = s[i];
                i += 1;
                if was == c {
                    break;
                }
            }
            continue;
        }
        put(&mut out, at, c, i);
        i += 1;
    }
    at.push(s.len()); // one past the end, for the End token
    out
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r'])
}

/// Reads SQL text (a query, or a fragment) into pieces. `holes` says whether `{{ }}` is
/// allowed. Errors go to `d`, or to `err` when `d` is None.
// `ok = false` just before a `return false` is dilc's shape, kept.
#[allow(clippy::too_many_arguments, unused_assignments)]
pub fn qry_parse_template(raw: &str, loc: Loc, holes: bool, mut d: Option<&mut Diags>, f: &mut QryFile, out: &mut QTemplate, mut err: Option<&mut String>, mut err_loc: Option<&mut Loc>) -> bool {
    out.clear();
    let rb = raw.as_bytes();
    let mut ok = true;
    let mut text: Vec<u8> = Vec::new();
    let mut text_loc = loc_at(loc, raw, 0);

    macro_rules! fail {
        ($at:expr, $m:expr) => {{
            let l = loc_at(loc, raw, $at);
            let m: String = $m;
            if let Some(dd) = d.as_deref_mut() {
                dd.error(l, m);
            } else if let Some(e) = err.as_deref_mut()
                && e.is_empty()
            {
                *e = m;
                if let Some(el) = err_loc.as_deref_mut() {
                    *el = l;
                }
            }
            ok = false;
        }};
    }
    let flush = |text: &mut Vec<u8>, out: &mut QTemplate, text_loc: Loc| {
        if text.is_empty() {
            return;
        }
        out.push(QPiece { kind: QPieceKind::Text, loc: text_loc, text: String::from_utf8_lossy(text).into_owned(), ..QPiece::default() });
        text.clear();
    };

    let mut i = 0;
    while i < rb.len() {
        let c = rb[i];
        if c == b'\\' && i + 1 < rb.len() {
            let n = rb[i + 1];
            if text.is_empty() {
                text_loc = loc_at(loc, raw, i);
            }
            match n {
                b'n' => text.push(b'\n'),
                b't' => text.push(b'\t'),
                b'r' => text.push(b'\r'),
                b'0' => text.push(0),
                b'{' | b'}' | b'\\' | b'"' | b'\'' => text.push(n),
                // Any other backslash is the SQL's own and stays (dilc review 2026-10-19).
                _ => {
                    text.push(b'\\');
                    text.push(n);
                }
            }
            i += 2;
            continue;
        }
        if c == b'{' {
            if i + 1 < rb.len() && rb[i + 1] == b'{' {
                if !holes {
                    fail!(i, "a fragment cannot hold a {{ }}; the hole it sits in is the place to branch".into());
                    return false;
                }
                let Some(end) = find_hole_end(rb, i) else {
                    fail!(i, "a {{ is never closed by a }}".into());
                    return false;
                };
                flush(&mut text, out, text_loc);
                let hole_loc = loc_at(loc, raw, i + 2);
                let mut back = Vec::new();
                let body = normalize_hole(&rb[i + 2..end], &mut back);
                let body = String::from_utf8_lossy(&body).into_owned();
                let mut sub = Diags::new("");
                let mut toks = lex(&body, &mut sub, LexOptions { multiline_strings: true, ..LexOptions::default() });
                // Where the tokens are in the .qry, not in the hole: each one's offset in the
                // body, back to its offset in `raw`, walked once.
                {
                    let mut walked = i + 2;
                    let mut wl = hole_loc;
                    for t in toks.iter_mut() {
                        let b = t.begin.min(back.len() - 1);
                        let want = i + 2 + back[b];
                        if want < walked {
                            continue; // never: tokens come in order
                        }
                        while walked < want && walked < rb.len() {
                            if rb[walked] == b'\n' {
                                wl.line += 1;
                                wl.col = 1;
                            } else {
                                wl.col += 1;
                            }
                            walked += 1;
                        }
                        t.loc.line = wl.line;
                        t.loc.col = wl.col;
                    }
                }
                for e in sub.items() {
                    let mut l = e.loc;
                    if l.line == 1 {
                        l.col += hole_loc.col - 1;
                    }
                    l.line += hole_loc.line - 1;
                    if let Some(dd) = d.as_deref_mut() {
                        dd.error(l, e.msg.clone());
                    }
                    ok = false;
                }
                if !ok {
                    return false;
                }
                if toks.len() <= 1 {
                    fail!(i, "an empty {{ }}: it needs an expression that writes the text".into());
                    return false;
                }
                let mut hold = Diags::new("");
                let (e, to) = match d.as_deref_mut() {
                    Some(dd) => qry_parse_expr(&toks, 0, dd, f),
                    None => qry_parse_expr(&toks, 0, &mut hold, f),
                };
                if e.is_none() || toks[to].kind != Tok::End {
                    if e.is_some()
                        && let Some(dd) = d.as_deref_mut()
                    {
                        let what = if toks[to].kind == Tok::String { "string".to_string() } else { format!("`{}`", toks[to].text) };
                        dd.error(toks[to].loc, format!("unexpected {what} in a {{{{ }}}}"));
                    }
                    if d.is_none()
                        && let Some(er) = err.as_deref_mut()
                        && er.is_empty()
                    {
                        *er = "a {{ }} does not read".into();
                    }
                    return false;
                }
                out.push(QPiece { kind: QPieceKind::Hole, loc: hole_loc, expr: e, id: f.next_id, ..QPiece::default() });
                f.next_id += 1;
                i = end + 2;
                text_loc = loc_at(loc, raw, i);
                continue;
            }

            // {name} or {name:int}
            let Some(close) = raw[i + 1..].find('}').map(|x| x + i + 1) else {
                fail!(i, "a { is never closed; a literal brace is written \\{".into());
                return false;
            };
            let inner = trim(&raw[i + 1..close]).to_string();
            let mut name = inner.clone();
            let mut as_ = String::new();
            let colon = inner.find(':');
            if let Some(cn) = colon {
                name = trim(&inner[..cn]).to_string();
                as_ = trim(&inner[cn + 1..]).to_string();
            }
            // `{post.userId}`: a member of the instance.
            let member_bind = name.find('.').is_some_and(|dot| qry_is_identifier(&name[..dot]) && qry_is_identifier(&name[dot + 1..]));
            if !qry_is_identifier(&name) && !member_bind {
                fail!(i, format!("\"{{{inner}}}\" is not a bind: it holds a property's name (write \\{{ for a literal brace, {{{{ }}}} for a hole)"));
                return false;
            }
            if colon.is_some() && as_.is_empty() {
                fail!(i, format!("{{{name}:}}: after the colon comes how it is bound, `int` or `text` (or leave the colon out)"));
                return false;
            }
            if !as_.is_empty() && as_ != "int" && as_ != "text" {
                fail!(i, format!("{{{name}:{as_}}}: a bind is bound as `int` or `text`"));
                return false;
            }
            flush(&mut text, out, text_loc);
            out.push(QPiece { kind: QPieceKind::Bind, loc: loc_at(loc, raw, i), text: name, as_, id: f.next_id, ..QPiece::default() });
            f.next_id += 1;
            i = close + 1;
            text_loc = loc_at(loc, raw, i);
            continue;
        }
        if c == b'}' {
            fail!(i, "a lone } closes nothing here; a literal brace is written \\}".into());
            return false;
        }
        if text.is_empty() {
            text_loc = loc_at(loc, raw, i);
        }
        text.push(c);
        i += 1;
    }
    flush(&mut text, out, text_loc);
    ok
}

// ---- the expression, back as text ----

/// The text of an expression, back as written, for --dump-qry.
pub fn qry_expr_text(e: &QExpr) -> String {
    let sub = |p: &Option<QExprPtr>| qry_expr_text(p.as_ref().expect("an operand"));
    match e.kind {
        QExprKind::Int => e.i.to_string(),
        QExprKind::Real => format_g_prec(e.r, 17),
        QExprKind::Bool => (if e.b { "true" } else { "false" }).into(),
        QExprKind::Null => "null".into(),
        QExprKind::Str => format!("\"{}\"", escape_for_dump(&unescape_plain(&e.text))),
        QExprKind::Name => e.text.clone(),
        QExprKind::Member => format!("{}.{}", e.text, e.member),
        QExprKind::Unary => format!("{}{}", e.text, sub(&e.a)),
        QExprKind::Binary => format!("({} {} {})", sub(&e.a), e.text, sub(&e.b2)),
        QExprKind::Ternary => format!("({} ? {} : {})", sub(&e.a), sub(&e.b2), sub(&e.c)),
    }
}

// ---- types ----

fn find_prop<'s>(sc: &QScope<'s>, name: &str) -> Option<&'s QryProp> {
    sc.props?.iter().find(|p| p.name == name)
}

fn find_enum<'s>(sc: &QScope<'s>, name: &str) -> Option<&'s QryEnum> {
    sc.enums?.iter().find(|e| e.name == name)
}

pub fn ty_of_prop(p: &QryProp) -> QTy {
    let (k, en) = match p.ty.kind {
        QType::Int => (QTyK::Int, String::new()),
        QType::Real => (QTyK::Real, String::new()),
        QType::Bool => (QTyK::Bool, String::new()),
        QType::String => (QTyK::String, String::new()),
        QType::IntList => (QTyK::IntList, String::new()),
        QType::RealList => (QTyK::RealList, String::new()),
        QType::StringList => (QTyK::StringList, String::new()),
        QType::Enum => (QTyK::Enum, p.ty.en.clone()),
    };
    QTy { k, en, optional: p.omit }
}

fn ty_name(t: &QTy) -> &'static str {
    match t.k {
        QTyK::Unknown => "?",
        QTyK::Int => "an int",
        QTyK::Real => "a real",
        QTyK::Bool => "a bool",
        QTyK::String => "a string",
        QTyK::Null => "null",
        QTyK::Enum => "an enum",
        QTyK::IntList => "a list<int>",
        QTyK::RealList => "a list<real>",
        QTyK::StringList => "a list<string>",
        QTyK::Native => "a member of the instance",
    }
}

fn numeric(t: &QTy) -> bool {
    t.k == QTyK::Int || t.k == QTyK::Real
}

/// The names an error names neighbours from.
fn names_in_scope(sc: &QScope) -> Vec<String> {
    let mut v: Vec<String> = sc.props.map(|p| p.iter().map(|x| x.name.clone()).collect()).unwrap_or_default();
    if sc.has_table {
        v.push("table".into());
    }
    v
}

/// A condition: a bool, or a property that is optional (true when set) -- except an
/// optional bool, which is its value.
fn condition_ok(e: &QExpr, t: &QTy, d: Option<&mut Diags>, what: &str) -> bool {
    if t.k == QTyK::Bool || t.k == QTyK::Native {
        return true;
    }
    if e.kind == QExprKind::Name && t.optional {
        return true;
    }
    if t.k != QTyK::Unknown
        && let Some(d) = d
    {
        let tail = if e.kind == QExprKind::Name { format!("; compare it with something (`{} != null` asks whether an optional property is set)", e.text) } else { String::new() };
        d.error(e.loc, format!("{what} needs a bool, and this is {}{tail}", ty_name(t)));
    }
    false
}

/// Whether `e`, of type `t`, is a condition, with the diagnostic that says why not.
pub fn qry_condition_ok(e: &QExpr, t: &QTy, d: Option<&mut Diags>, what: &str) -> bool {
    condition_ok(e, t, d, what)
}

/// A whole number as a C++ expression of int64_t.
pub fn qry_int64_cxx(v: i64) -> String {
    if v == i64::MIN { "(-9223372036854775807 - 1)".into() } else { v.to_string() }
}

/// A real literal as a hole writes it: the shortest text that reads back as the same
/// double, always with a point or exponent.
pub fn qry_real_text(v: f64) -> String {
    let mut s = String::new();
    for prec in 1..=17 {
        s = format_g_prec(v, prec);
        if s.parse::<f64>().unwrap_or(0.0) == v {
            break;
        }
    }
    // `1e+20` is SQL too, but `5` would read as an integer: keep it a real.
    if !s.contains(['.', 'e', 'E', 'n']) {
        s += ".0";
    }
    s
}

/// The type of an expression, with the diagnostics of a type that does not work (`d` may
/// be None: the emitter asks again, quietly).
pub fn qry_type_of(e: &QExpr, sc: &QScope, mut d: Option<&mut Diags>) -> QTy {
    let ty = |k: QTyK| QTy { k, ..QTy::default() };
    let fail = QTy::default;
    fn sub(p: &Option<QExprPtr>) -> &QExpr {
        p.as_deref().expect("an operand")
    }
    match e.kind {
        QExprKind::Int => ty(QTyK::Int),
        QExprKind::Real => ty(QTyK::Real),
        QExprKind::Bool => ty(QTyK::Bool),
        QExprKind::Str => ty(QTyK::String),
        QExprKind::Null => ty(QTyK::Null),
        QExprKind::Name => {
            if let Some(p) = find_prop(sc, &e.text) {
                return ty_of_prop(p);
            }
            if e.text == "table" && sc.has_table {
                return ty(QTyK::String);
            }
            if let Some(en) = find_enum(sc, &e.text) {
                // An enum with no values is refused by sema (review 2026-11-04g).
                if let Some(d) = d {
                    let v = en.values.first().map_or("Value", |v| v.name.as_str());
                    d.error(e.loc, format!("{} is an enum; write one of its values, {}.{v}", e.text, e.text));
                }
                return fail();
            }
            if let Some(d) = d {
                if e.text == "table" {
                    d.error(e.loc, "`table` is not set here: this query says no `table:`, and neither does its group");
                } else {
                    d.error(e.loc, format!("there is no property called {}{}", e.text, did_you_mean(&e.text, &names_in_scope(sc))));
                }
            }
            fail()
        }
        QExprKind::Member => {
            if !sc.instance.is_empty() && e.text == sc.instance {
                return ty(QTyK::Native);
            }
            if let Some(en) = find_enum(sc, &e.text) {
                if en.values.iter().any(|v| v.name == e.member) {
                    return QTy { k: QTyK::Enum, en: en.name.clone(), optional: false };
                }
                if let Some(d) = d {
                    let names: Vec<String> = en.values.iter().map(|v| v.name.clone()).collect();
                    d.error(e.loc, format!("{} has no value called {}{}", en.name, e.member, did_you_mean(&e.member, &names)));
                }
                return fail();
            }
            if let Some(p) = find_prop(sc, &e.text) {
                let pt = ty_of_prop(p);
                if e.member == "length" && matches!(pt.k, QTyK::String | QTyK::IntList | QTyK::RealList | QTyK::StringList) {
                    return ty(QTyK::Int);
                }
                if let Some(d) = d {
                    if e.member == "length" {
                        d.error(e.loc, format!("`.length` is the length of a string or a list, and {} is {}", e.text, ty_name(&pt)));
                    } else {
                        d.error(e.loc, format!("{} has no member called {} (a string or a list has `length`; members of an instance arrive with `instance:`)", e.text, e.member));
                    }
                }
                return fail();
            }
            if let Some(d) = d {
                d.error(e.loc, format!("{} is neither an enum nor a property{}", e.text, did_you_mean(&e.text, &names_in_scope(sc))));
            }
            fail()
        }
        QExprKind::Unary => {
            let a = qry_type_of(sub(&e.a), sc, d.as_deref_mut());
            if a.k == QTyK::Unknown {
                return fail();
            }
            if e.text == "!" {
                if !condition_ok(sub(&e.a), &a, d, "`not`") {
                    return fail();
                }
                return ty(QTyK::Bool);
            }
            if a.k == QTyK::Native {
                return ty(QTyK::Native);
            }
            if !numeric(&a) {
                if let Some(d) = d {
                    d.error(e.loc, format!("`-` needs a number, and this is {}", ty_name(&a)));
                }
                return fail();
            }
            ty(a.k)
        }
        QExprKind::Binary => {
            let a = qry_type_of(sub(&e.a), sc, d.as_deref_mut());
            let b = qry_type_of(sub(&e.b2), sc, d.as_deref_mut());
            if a.k == QTyK::Unknown || b.k == QTyK::Unknown {
                return fail();
            }
            let op = e.text.as_str();
            if op == "&&" || op == "||" {
                let what = if op == "&&" { "`and`" } else { "`or`" };
                if !condition_ok(sub(&e.a), &a, d.as_deref_mut(), what) || !condition_ok(sub(&e.b2), &b, d, what) {
                    return fail();
                }
                return ty(QTyK::Bool);
            }
            // A member of the instance is whatever the app's class says.
            if a.k == QTyK::Native || b.k == QTyK::Native {
                let cmp = matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=");
                if (a.k == QTyK::Null && b.k == QTyK::Null) || ((a.k == QTyK::Null || b.k == QTyK::Null) && !cmp) {
                    if let Some(d) = d {
                        d.error(e.loc, "`null` can only be compared, with == or !=");
                    }
                    return fail();
                }
                return ty(if cmp { QTyK::Bool } else { QTyK::Native });
            }
            if op == "==" || op == "!=" {
                if a.k == QTyK::Null || b.k == QTyK::Null {
                    let other = if a.k == QTyK::Null { sub(&e.b2) } else { sub(&e.a) };
                    if a.k == QTyK::Null && b.k == QTyK::Null {
                        if let Some(d) = d {
                            d.error(e.loc, format!("`null {op} null` compares nothing"));
                        }
                        return fail();
                    }
                    // Only a property can be unset (dilc review 2026-10-19).
                    if other.kind != QExprKind::Name || find_prop(sc, &other.text).is_none() {
                        if let Some(d) = d {
                            let tail = if other.kind == QExprKind::Name || other.kind == QExprKind::Member { format!(": `{}` always has a value", qry_expr_text(other)) } else { String::new() };
                            d.error(e.loc, format!("only a property can be compared with null{tail}"));
                        }
                        return fail();
                    }
                    return ty(QTyK::Bool);
                }
                let same = if a.k == b.k { a.k != QTyK::Enum || a.en == b.en } else { numeric(&a) && numeric(&b) };
                let is_list = matches!(a.k, QTyK::IntList | QTyK::RealList | QTyK::StringList);
                if !same || is_list {
                    if let Some(d) = d {
                        d.error(e.loc, format!("cannot compare {} with {}", ty_name(&a), ty_name(&b)));
                    }
                    return fail();
                }
                return ty(QTyK::Bool);
            }
            if matches!(op, "<" | "<=" | ">" | ">=") {
                let ok = (numeric(&a) && numeric(&b)) || (a.k == QTyK::String && b.k == QTyK::String);
                if !ok {
                    if let Some(d) = d {
                        d.error(e.loc, format!("`{op}` compares two numbers or two strings, and these are {} and {}", ty_name(&a), ty_name(&b)));
                    }
                    return fail();
                }
                return ty(QTyK::Bool);
            }
            if op == "+" && a.k == QTyK::String && b.k == QTyK::String {
                return ty(QTyK::String);
            }
            if op == "%" {
                if a.k != QTyK::Int || b.k != QTyK::Int {
                    if let Some(d) = d {
                        d.error(e.loc, "`%` takes two ints");
                    }
                    return fail();
                }
                return ty(QTyK::Int);
            }
            if numeric(&a) && numeric(&b) {
                return ty(if a.k == QTyK::Real || b.k == QTyK::Real { QTyK::Real } else { QTyK::Int });
            }
            if let Some(d) = d {
                let or_s = if op == "+" { " or two strings" } else { "" };
                d.error(e.loc, format!("`{op}` needs two numbers{or_s}, and these are {} and {}", ty_name(&a), ty_name(&b)));
            }
            fail()
        }
        QExprKind::Ternary => {
            let c = qry_type_of(sub(&e.a), sc, d.as_deref_mut());
            let a = qry_type_of(sub(&e.b2), sc, d.as_deref_mut());
            let b = qry_type_of(sub(&e.c), sc, d.as_deref_mut());
            if c.k == QTyK::Unknown || a.k == QTyK::Unknown || b.k == QTyK::Unknown {
                return fail();
            }
            if !condition_ok(sub(&e.a), &c, d.as_deref_mut(), "the condition of `? :`") {
                return fail();
            }
            if a.k == QTyK::Native || b.k == QTyK::Native {
                return ty(QTyK::Native);
            }
            if a.k == b.k && (a.k != QTyK::Enum || a.en == b.en) {
                return QTy { k: a.k, en: a.en, optional: false };
            }
            if numeric(&a) && numeric(&b) {
                return ty(QTyK::Real);
            }
            if let Some(d) = d {
                d.error(e.loc, format!("the two sides of `? :` are {} and {}; they have to be the same kind of thing", ty_name(&a), ty_name(&b)));
            }
            fail()
        }
    }
}

// ---- what a hole can write ----

const MAX_ALTS: usize = 4096;

fn alt_text_of(p: &QTemplate) -> String {
    p.iter().map(|x| if x.kind == QPieceKind::Text { x.text.clone() } else { format!("{{{}}}", x.text) }).collect()
}

fn text_only(s: &str) -> QTemplate {
    if s.is_empty() {
        return Vec::new();
    }
    vec![QPiece { kind: QPieceKind::Text, text: s.into(), ..QPiece::default() }]
}

fn alts_of(e: &QExpr, sc: &QScope, out: &mut Vec<QAlt>, why: &mut String) -> bool {
    match e.kind {
        QExprKind::Str => {
            out.push(QAlt { pieces: e.frag.clone() });
            true
        }
        QExprKind::Int => {
            out.push(QAlt { pieces: text_only(&e.i.to_string()) });
            true
        }
        QExprKind::Real => {
            out.push(QAlt { pieces: text_only(&qry_real_text(e.r)) });
            true
        }
        QExprKind::Name => {
            if e.text == "table" && sc.has_table && find_prop(sc, "table").is_none() {
                out.push(QAlt { pieces: text_only(sc.table) });
                return true;
            }
            if let Some(p) = find_prop(sc, &e.text) {
                if p.ty.kind == QType::Enum
                    && let Some(en) = find_enum(sc, &p.ty.en)
                {
                    for v in &en.values {
                        out.push(QAlt { pieces: text_only(&v.name) });
                    }
                    return true;
                }
                let art = if p.ty.kind == QType::Int { "an " } else { "a " };
                *why = format!(
                    "`{}` is {art}{} property the app fills in: the hole writes its value into the SQL as text, unchecked at build time",
                    e.text,
                    qtype_name(p.ty.kind)
                );
                return false;
            }
            *why = format!("`{}` is not known at build time", e.text);
            false
        }
        QExprKind::Member => {
            if find_enum(sc, &e.text).is_some() {
                out.push(QAlt { pieces: text_only(&e.member) });
                return true;
            }
            *why = format!("`{}.{}` is not known at build time", e.text, e.member);
            false
        }
        QExprKind::Ternary => {
            let (mut a, mut b) = (Vec::new(), Vec::new());
            if !alts_of(e.b2.as_deref().expect("an arm"), sc, &mut a, why) || !alts_of(e.c.as_deref().expect("an arm"), sc, &mut b, why) {
                return false;
            }
            let mut seen = HashSet::new();
            for x in a.into_iter().chain(b) {
                if seen.insert(alt_text_of(&x.pieces)) {
                    out.push(x);
                }
            }
            true
        }
        QExprKind::Binary => {
            // Arithmetic writes a number the app's values make: known at run time only.
            if e.text != "+" || qry_type_of(e, sc, None).k != QTyK::String {
                *why = format!("`{}` is arithmetic: the hole writes the number it comes to, which is not known at build time", qry_expr_text(e));
                return false;
            }
            let (mut a, mut b) = (Vec::new(), Vec::new());
            if !alts_of(e.a.as_deref().expect("an operand"), sc, &mut a, why) || !alts_of(e.b2.as_deref().expect("an operand"), sc, &mut b, why) {
                return false;
            }
            if a.len() * b.len() > MAX_ALTS {
                *why = "too many texts to list".into();
                return false;
            }
            for x in &a {
                for y in &b {
                    let mut z = x.clone();
                    z.pieces.extend(y.pieces.iter().cloned());
                    out.push(z);
                }
            }
            true
        }
        _ => {
            *why = format!("`{}` is not text known at build time", qry_expr_text(e));
            false
        }
    }
}

/// What a hole may write: every text it can come to, each as pieces; false when at least
/// one branch writes something unknowable, and `why` says what.
pub fn qry_hole_alts(e: &QExpr, sc: &QScope, alts: &mut Vec<QAlt>, why: &mut String) -> bool {
    alts.clear();
    if !alts_of(e, sc, alts, why) {
        alts.clear();
        return false;
    }
    true
}

/// Whether an expression reads a member of the instance.
pub fn qry_reads_instance(e: &QExpr, sc: &QScope) -> bool {
    if sc.instance.is_empty() {
        return false;
    }
    if e.kind == QExprKind::Member && e.text == sc.instance {
        return true;
    }
    [&e.a, &e.b2, &e.c].into_iter().flatten().any(|p| qry_reads_instance(p, sc))
}
