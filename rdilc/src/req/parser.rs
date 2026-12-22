//! The .req parser (dil_req_parser.cpp 110..1323).
//!
//! Recursive descent over the tokens the shared lexer produced, as a flat loop over
//! keywords. Errors are reported through Diags and the item is skipped to the next line
//! that starts with a keyword, so one mistyped line does not cascade into twenty.

use super::ast::*;
use crate::ast::NativeBlock;
use crate::diag::{Diags, Loc};
use crate::lexer::{Tok, Token};
use crate::qry::ast::qry_whole_number;
use crate::sema::cfmt::format_g_prec;

/// A string literal's escapes, which the lexer left alone.
pub fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(e) = it.next() else {
            out.push(c);
            break;
        };
        out.push(match e {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            '0' => '\0',
            other => other,
        });
    }
    out
}

/// The keywords a block's items start with: where recovery after an error lands.
fn starts_item(s: &str) -> bool {
    const WORDS: [&str; 20] =
        ["id", "use", "base", "url", "verb", "header", "param", "timeout", "retry", "redirects", "cookies", "proxy", "agent", "tls", "auth", "result", "discard", "body", "type", "member"];
    WORDS.contains(&s)
}

struct Parser<'a> {
    t: &'a [Token],
    d: &'a mut Diags,
    i: usize,
}

/// A number default as dilc writes it: %lld for an int, %.17g for a real.
fn number_text(int: bool, whole: i64, real: f64) -> String {
    if int { whole.to_string() } else { format_g_prec(real, 17) }
}

impl Parser<'_> {
    // ---- the token stream ----

    fn cur(&self) -> &Token {
        &self.t[self.i.min(self.t.len() - 1)]
    }
    fn peek(&self) -> &Token {
        &self.t[(self.i + 1).min(self.t.len() - 1)]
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
        self.i + 1 < self.t.len() && self.t[self.i + 1].kind == Tok::Punct && self.t[self.i + 1].text == s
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
    fn err(&mut self, loc: Loc, msg: impl Into<String>) {
        self.d.error(loc, msg);
    }
    fn cur_loc(&self) -> Loc {
        self.cur().loc
    }

    /// After a bad item: forward to the next thing that looks like the start of one, or to
    /// the block's closing brace.
    fn skip_item(&mut self) {
        while !self.at_end() && !self.is_punct("}") && !(self.cur().kind == Tok::Ident && starts_item(&self.cur().text)) {
            self.next();
        }
    }

    fn skip_to_block_start(&mut self) {
        while !self.at_end() && !self.is_punct("}") {
            self.next();
        }
        self.eat_punct("}");
    }

    fn run(&mut self) -> ReqFile {
        let mut f = ReqFile::default();
        loop {
            if self.at_end() {
                break;
            }
            if self.is_ident("native") {
                let loc = self.cur_loc();
                self.next();
                if self.cur().kind != Tok::Raw {
                    self.err(loc, "native must be followed by a { } block");
                    self.skip_to_block_start();
                    continue;
                }
                let text = self.cur().text.clone();
                f.natives.push(NativeBlock { line: self.cur().loc.line, text: text.clone() });
                if !f.native.is_empty() {
                    f.native.push('\n');
                }
                f.native += &text;
                self.next();
                continue;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "a .req is a list of request blocks; expected a block name");
                self.next();
                continue;
            }
            let mut b = ReqBlock { loc: self.cur_loc(), name: self.cur().text.clone(), ..ReqBlock::default() };
            self.next();
            if !self.eat_punct("{") {
                self.err(b.loc, format!("expected {{ after the block name {}", b.name));
                self.skip_to_block_start();
                continue;
            }
            self.parse_block(&mut b);
            f.blocks.push(b);
        }
        f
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

    fn int_value(&mut self) -> Option<i32> {
        if self.cur().kind != Tok::Number || !self.cur().is_int {
            self.err(self.cur_loc(), "expected a whole number");
            return None;
        }
        // (int) of a double past INT_MAX is undefined (dilc review 2026-10-19 RN-11).
        let n = self.cur().num;
        if !(-2147483648.0..=2147483647.0).contains(&n) {
            self.err(self.cur_loc(), format!("{} does not fit a 32-bit count", self.cur().text));
            self.next();
            return None;
        }
        self.next();
        Some(n as i32)
    }

    fn on_off(&mut self) -> Option<bool> {
        if self.is_ident("on") || self.is_ident("true") {
            self.next();
            return Some(true);
        }
        if self.is_ident("off") || self.is_ident("false") {
            self.next();
            return Some(false);
        }
        self.err(self.cur_loc(), "expected on or off");
        None
    }

    fn field_type(&mut self) -> Option<ReqType> {
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "expected a field type: string, int, real, bool, list<string> or file");
            return None;
        }
        let s = self.cur().text.clone();
        let simple = match s.as_str() {
            "string" => Some(ReqType::String),
            "int" => Some(ReqType::Int),
            "real" => Some(ReqType::Real),
            "bool" => Some(ReqType::Bool),
            "file" => Some(ReqType::File),
            _ => None,
        };
        if let Some(t) = simple {
            self.next();
            return Some(t);
        }
        if s == "list" {
            let loc = self.cur_loc();
            self.next();
            if !self.eat_punct("<") || !self.eat_ident("string") || !self.eat_punct(">") {
                self.err(loc, "the only list a field may be is list<string>");
                return None;
            }
            return Some(ReqType::StringList);
        }
        self.err(self.cur_loc(), format!("\"{s}\" is not a field type: string, int, real, bool, list<string> or file"));
        None
    }

    /// `true` / `false` as a default's text.
    fn bool_default(&mut self) -> Option<String> {
        for w in ["true", "false"] {
            if self.is_ident(w) {
                self.next();
                return Some(w.into());
            }
        }
        self.err(self.cur_loc(), "a bool default is true or false");
        None
    }

    /// An int or real default: `-`? number, read from its digits when an int (review
    /// 2026-11-08).
    fn number_default(&mut self, int: bool, kind_name: &str) -> Option<String> {
        let negative = self.eat_punct("-");
        if self.cur().kind != Tok::Number {
            self.err(self.cur_loc(), format!("a {kind_name} default is a number"));
            return None;
        }
        if int && !self.cur().is_int {
            self.err(self.cur_loc(), "an int default is a whole number");
            return None;
        }
        let mut whole = 0;
        if int {
            match qry_whole_number(self.cur(), negative) {
                Some(w) => whole = w,
                None => {
                    self.err(self.cur_loc(), "an int default is a whole number a 64-bit int can hold");
                    return None;
                }
            }
        }
        let n = self.cur().num;
        let s = number_text(int, whole, if negative { -n } else { n });
        self.next();
        Some(s)
    }

    /// What follows a ':' in a field declaration.
    fn field_default(&mut self, f: &mut ReqField) -> bool {
        if self.is_ident("null") {
            // Not a value: a field that is simply left out when it is unset.
            f.omit = true;
            self.next();
            return true;
        }
        f.has_default = true;
        if f.ty == ReqType::StringList {
            if !self.eat_punct("[") {
                self.err(self.cur_loc(), "a list<string> default is a list: [\"a\", \"b\"]");
                return false;
            }
            if self.eat_punct("]") {
                return true;
            }
            loop {
                let Some(one) = self.string_value() else { return false };
                f.def_list.push(one);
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
        let v = match f.ty {
            ReqType::String => self.string_value(),
            ReqType::Bool => self.bool_default(),
            ReqType::Int | ReqType::Real => self.number_default(f.ty == ReqType::Int, req_type_name(f.ty)),
            _ => return false,
        };
        match v {
            Some(s) => {
                f.def = s;
                true
            }
            None => false,
        }
    }

    fn parse_field(&mut self, b: &mut ReqBlock, place: ReqPlace) {
        let mut f = ReqField { loc: self.cur_loc(), place, ..ReqField::default() };
        let Some(t) = self.field_type() else {
            self.skip_item();
            return;
        };
        f.ty = t;
        let Some(w) = self.string_value() else {
            self.skip_item();
            return;
        };
        f.wire = w;
        // `param post file "photo" type "image/png"`: only a file field has one.
        if self.is_ident("type") {
            let at = self.cur_loc();
            self.next();
            let Some(ct) = self.string_value() else {
                self.skip_item();
                return;
            };
            f.ctype = ct;
            if f.ty != ReqType::File {
                self.err(at, "only a `file` field says what `type` it is");
            }
        }
        if self.eat_punct(":") && !self.field_default(&mut f) {
            self.skip_item();
            return;
        }
        if self.eat_ident("as") {
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "`as` names the setter, and a setter's name is an identifier");
                self.skip_item();
                return;
            }
            f.as_ = self.cur().text.clone();
            self.next();
        }
        b.fields.push(f);
    }

    /// A C++ type as a .req writes it bare: app::Tag, or Created. The shared lexer has no
    /// `::` token, so this is an identifier followed by `: :` pairs.
    fn type_name(&mut self) -> Option<String> {
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "expected a type name");
            return None;
        }
        let mut out = self.cur().text.clone();
        self.next();
        while self.is_punct(":") && self.peek().kind == Tok::Punct && self.peek().text == ":" {
            self.next();
            self.next();
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "expected a name after ::");
                return None;
            }
            out += "::";
            out += &self.cur().text;
            self.next();
        }
        Some(out)
    }

    /// What follows a ':' in a member declaration.
    fn member_default(&mut self, m: &mut ReqMember) -> bool {
        if self.is_ident("null") {
            m.omit = true;
            self.next();
            return true;
        }
        if matches!(m.kind, ReqMemberKind::Object | ReqMemberKind::ObjectList | ReqMemberKind::StringList) {
            self.err(self.cur_loc(), format!("a {} member takes `: null` and no other default", req_member_kind_name(m.kind)));
            return false;
        }
        m.has_default = true;
        let v = match m.kind {
            ReqMemberKind::String => self.string_value(),
            ReqMemberKind::Bool => self.bool_default(),
            ReqMemberKind::Int | ReqMemberKind::Real => self.number_default(m.kind == ReqMemberKind::Int, req_member_kind_name(m.kind)),
            _ => return false,
        };
        match v {
            Some(s) => {
                m.def = s;
                true
            }
            None => false,
        }
    }

    /// `member <kind> "name" [path "/a/b"] [: default] [{ ... }]`
    fn parse_member(&mut self, into: &mut Vec<ReqMember>, loc: Loc) {
        let mut m = ReqMember { loc, ..ReqMember::default() };
        if self.cur().kind != Tok::Ident {
            self.err(self.cur_loc(), "a member's type is string, int, real, bool, list or object");
            self.skip_item();
            return;
        }
        let kind = self.cur().text.clone();
        self.next();
        match kind.as_str() {
            "string" => m.kind = ReqMemberKind::String,
            "int" => m.kind = ReqMemberKind::Int,
            "real" => m.kind = ReqMemberKind::Real,
            "bool" => m.kind = ReqMemberKind::Bool,
            "list" | "object" => {
                // `list<app::Tag>` and a bare `list` are the same thing; `list<string>` is the
                // one that needs no block.
                if self.eat_punct("<") {
                    let Some(p) = self.type_name() else {
                        self.skip_item();
                        return;
                    };
                    m.param = p;
                    if !self.eat_punct(">") {
                        self.err(self.cur_loc(), format!("expected > after {}", m.param));
                        self.skip_item();
                        return;
                    }
                }
                if kind == "list" && m.param == "string" {
                    m.kind = ReqMemberKind::StringList;
                    m.param.clear();
                } else {
                    m.kind = if kind == "list" { ReqMemberKind::ObjectList } else { ReqMemberKind::Object };
                }
            }
            _ => {
                self.err(loc, format!("\"{kind}\" is not a member type: string, int, real, bool, list or object"));
                self.skip_item();
                return;
            }
        }
        let Some(n) = self.string_value() else {
            self.skip_item();
            return;
        };
        m.name = n;
        if self.eat_ident("path") {
            let Some(p) = self.string_value() else {
                self.skip_item();
                return;
            };
            m.path = p;
            m.has_path = true;
        }
        if self.eat_punct(":") && !self.member_default(&mut m) {
            self.skip_item();
            return;
        }
        if m.kind == ReqMemberKind::Object || m.kind == ReqMemberKind::ObjectList {
            if !self.is_punct("{") {
                self.err(m.loc, format!("\"{}\" is a {} member, so it needs a {{ }} saying what one is made of", m.name, req_member_kind_name(m.kind)));
                self.skip_item();
                return;
            }
            self.next();
            let (mut native, mut cxx, mut members) = (false, String::new(), Vec::new());
            self.parse_map_body(&mut native, &mut cxx, &mut members, m.loc);
            m.native = native;
            m.cxx = cxx;
            m.members = members;
        }
        into.push(m);
    }

    /// The inside of a mapped result, or of a nested member: one `type` line and the
    /// members. The opening brace has been eaten.
    fn parse_map_body(&mut self, native: &mut bool, cxx: &mut String, members: &mut Vec<ReqMember>, loc: Loc) {
        let mut has_type = false;
        loop {
            if self.at_end() {
                self.err(loc, "unterminated result block");
                return;
            }
            if self.eat_punct("}") {
                return;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), "a result block holds `type` and `member` lines");
                self.skip_item();
                continue;
            }
            let kw = self.cur().text.clone();
            let at = self.cur_loc();
            self.next();
            if kw == "type" {
                if has_type {
                    self.err(at, "a result block names one type");
                }
                has_type = true;
                *native = self.eat_ident("native");
                match self.string_value() {
                    Some(s) => *cxx = s,
                    None => self.skip_item(),
                }
                continue;
            }
            if kw == "member" {
                self.parse_member(members, at);
                continue;
            }
            self.err(at, format!("\"{kw}\" is not something a result block holds; it takes `type` and `member` lines"));
            self.skip_item();
        }
    }

    /// An optional `type "<content type>"` after a body kind.
    fn body_type(&mut self, b: &mut ReqBlock, loc: Loc) {
        if !self.is_ident("type") {
            return;
        }
        self.next();
        match self.string_value() {
            Some(ct) => b.body_type.put(ct, loc),
            None => self.skip_item(),
        }
    }

    /// body form | json | multipart | raw "<text>" | file "<path>", each with an optional
    /// `type "<content type>"` (dilc review 2026-10-19 RN-5).
    fn parse_body(&mut self, b: &mut ReqBlock, loc: Loc) {
        if b.body.set {
            self.err(loc, "a block says once what its body is made of");
        }
        for (w, k) in [("form", ReqBody::Form), ("json", ReqBody::Json), ("multipart", ReqBody::Multipart)] {
            if self.eat_ident(w) {
                b.body.put(k as i32, loc);
                self.body_type(b, loc);
                return;
            }
        }
        let raw = self.is_ident("raw");
        if !raw && !self.is_ident("file") {
            self.err(self.cur_loc(), "a body is `form`, `json`, `multipart`, `raw \"...\"` or `file \"...\"`");
            self.skip_item();
            return;
        }
        self.next();
        let Some(text) = self.string_value() else {
            self.skip_item();
            return;
        };
        b.body.put(if raw { ReqBody::Raw } else { ReqBody::File } as i32, loc);
        b.body_text.put(text, loc);
        self.body_type(b, loc);
    }

    fn parse_result(&mut self, b: &mut ReqBlock, loc: Loc) {
        if b.has_result {
            self.err(loc, "a request has exactly one result");
        }
        b.has_result = true;
        b.result_loc = loc;
        b.res = ReqResultSpec::default();
        if self.eat_ident("string") {
            b.result = ReqResult::Text;
            return;
        }
        if self.eat_ident("bytearray") {
            b.result = ReqResult::Bytes;
            return;
        }
        if self.eat_ident("file") {
            // result file "<dir>" "<name>" -- both templates, and both required.
            b.result = ReqResult::File;
            let dir = self.string_value();
            let ok = match dir {
                Some(d) => {
                    b.res.file_dir = d;
                    match self.string_value() {
                        Some(n) => {
                            b.res.file_name = n;
                            true
                        }
                        None => false,
                    }
                }
                None => false,
            };
            if !ok {
                self.err(loc, "a file result is `result file \"<dir>\" \"<name>\"`, and both are templates: result file \"{cache}/photos\" \"{id}-{Number}.jpg\"");
                self.skip_item();
            }
            return;
        }
        if !self.eat_ident("json") {
            self.err(self.cur_loc(), "a result is `string`, `bytearray` or `json`");
            self.skip_item();
            return;
        }
        if self.eat_ident("object") {
            // Untyped unless a block follows: a dil::json::Value.
            if !self.is_punct("{") {
                b.result = ReqResult::Json;
                return;
            }
            self.next();
            b.result = ReqResult::JsonObject;
            self.map_result(b, loc);
            return;
        }
        if !self.eat_ident("array") {
            self.err(self.cur_loc(), "a json result is `object` or `array`");
            self.skip_item();
            return;
        }
        b.result = ReqResult::JsonArray;
        // path, into model and key, in whatever order they were written.
        loop {
            if self.is_ident("path") {
                let at = self.cur_loc();
                self.next();
                if b.res.has_path {
                    self.err(at, "a result names one path");
                }
                let Some(p) = self.string_value() else {
                    self.skip_item();
                    return;
                };
                b.res.path = p;
                b.res.has_path = true;
                continue;
            }
            if self.is_ident("into") {
                let at = self.cur_loc();
                self.next();
                if !self.eat_ident("model") {
                    self.err(self.cur_loc(), "`into` takes `model \"<expression>\"`");
                    self.skip_item();
                    return;
                }
                let Some(m) = self.string_value() else {
                    self.skip_item();
                    return;
                };
                b.res.model = m;
                b.result = ReqResult::JsonModel;
                b.res.model_loc = at;
                continue;
            }
            if self.is_ident("key") {
                let at = self.cur_loc();
                self.next();
                let Some(k) = self.string_value() else {
                    self.skip_item();
                    return;
                };
                b.res.key = k;
                b.res.key_loc = at;
                continue;
            }
            break;
        }
        if !self.is_punct("{") {
            self.err(loc, "a json array result says what one element is made of: result json array path \"/people\" { type native \"app::Person\" ... }");
            self.skip_item();
            return;
        }
        self.next();
        self.map_result(b, loc);
    }

    /// The mapped result's body, into b.res.
    fn map_result(&mut self, b: &mut ReqBlock, loc: Loc) {
        let (mut native, mut cxx, mut members) = (false, String::new(), Vec::new());
        self.parse_map_body(&mut native, &mut cxx, &mut members, loc);
        b.res.native = native;
        b.res.cxx = cxx;
        b.res.members = members;
        b.res.has_type = !b.res.cxx.is_empty();
        b.res.type_loc = loc;
    }

    /// A string setting said once: `base`, `url`, `proxy`, `agent`.
    fn string_setting(&mut self, kw: &str, loc: Loc, into: &mut ReqOpt<String>) {
        let Some(v) = self.string_value() else {
            self.skip_item();
            return;
        };
        if into.set {
            self.err(loc, format!("a block has one {kw}"));
        }
        into.put(v, loc);
    }

    /// One `timeout <kind> <ms>` part: false when the number was bad.
    fn timeout_part(&mut self, into: &mut ReqOpt<i32>, what: &str, loc: Loc) -> bool {
        let Some(ms) = self.int_value() else { return false };
        if into.set {
            self.err(loc, format!("a block has one `timeout {what}`"));
        }
        into.put(ms, loc);
        true
    }

    fn parse_block(&mut self, b: &mut ReqBlock) {
        loop {
            if self.at_end() {
                self.err(b.loc, format!("unterminated block {}", b.name));
                return;
            }
            if self.eat_punct("}") {
                return;
            }
            if self.cur().kind != Tok::Ident {
                self.err(self.cur_loc(), format!("expected a declaration inside {}", b.name));
                self.skip_item();
                continue;
            }
            let kw = self.cur().text.clone();
            let loc = self.cur_loc();
            self.next();
            match kw.as_str() {
                "id" => {
                    if !self.eat_punct(":") {
                        self.err(loc, "the id is written `id: name`");
                    }
                    if self.cur().kind != Tok::Ident && self.cur().kind != Tok::String {
                        self.err(self.cur_loc(), "an id is a name");
                        self.skip_item();
                        continue;
                    }
                    if b.has_id {
                        self.err(loc, "a block has one id");
                    }
                    b.id = if self.cur().kind == Tok::String { unescape(&self.cur().text) } else { self.cur().text.clone() };
                    b.id_loc = loc;
                    b.has_id = true;
                    self.next();
                }
                "use" => {
                    let kind = if self.eat_ident("request") {
                        ReqUseKind::Request
                    } else if self.eat_ident("headers") {
                        ReqUseKind::Headers
                    } else if self.eat_ident("params") {
                        ReqUseKind::Params
                    } else {
                        self.err(self.cur_loc(), "use takes `request`, `headers` or `params`");
                        self.skip_item();
                        continue;
                    };
                    if self.cur().kind != Tok::Ident {
                        self.err(self.cur_loc(), "use names a block");
                        self.skip_item();
                        continue;
                    }
                    b.uses.push(ReqUse { loc, kind, name: self.cur().text.clone() });
                    self.next();
                }
                "base" => {
                    let mut o = std::mem::take(&mut b.base);
                    self.string_setting(&kw, loc, &mut o);
                    b.base = o;
                }
                "url" => {
                    let mut o = std::mem::take(&mut b.url);
                    self.string_setting(&kw, loc, &mut o);
                    b.url = o;
                }
                "verb" => {
                    if self.cur().kind != Tok::Ident {
                        self.err(self.cur_loc(), "a verb is get, post, put, patch, del or head");
                        self.skip_item();
                        continue;
                    }
                    let v = self.cur().text.clone();
                    let m = match v.as_str() {
                        "get" => method::GET,
                        "post" => method::POST,
                        "put" => method::PUT,
                        "patch" => method::PATCH,
                        "del" | "delete" => method::DELETE,
                        "head" => method::HEAD,
                        _ => -1,
                    };
                    if m < 0 {
                        self.err(self.cur_loc(), format!("\"{v}\" is not a verb: get, post, put, patch, del or head"));
                        self.skip_item();
                        continue;
                    }
                    if b.verb.set {
                        self.err(loc, "a block has one verb");
                    }
                    b.verb.put(m, loc);
                    self.next();
                }
                "header" => self.parse_field(b, ReqPlace::Header),
                "param" => {
                    // `param raw string "Base"`: sema checks it is interpolation-only.
                    let raw_loc = self.cur_loc();
                    let raw = self.eat_ident("raw");
                    let place = if self.eat_ident("get") {
                        ReqPlace::Query
                    } else if self.eat_ident("post") {
                        ReqPlace::Post
                    } else {
                        ReqPlace::Interp
                    };
                    let before = b.fields.len();
                    self.parse_field(b, place);
                    if raw && b.fields.len() > before {
                        let f = b.fields.last_mut().expect("just added");
                        f.raw = true;
                        f.loc = raw_loc;
                    }
                }
                "timeout" => {
                    let mut any = false;
                    let before = self.d.items().len(); // a bad number said its own error
                    let mut s = std::mem::take(&mut b.settings);
                    loop {
                        if self.eat_ident("connect") {
                            if !self.timeout_part(&mut s.connect_ms, "connect", loc) {
                                break;
                            }
                            any = true;
                            continue;
                        }
                        if self.eat_ident("read") {
                            if !self.timeout_part(&mut s.read_ms, "read", loc) {
                                break;
                            }
                            any = true;
                            continue;
                        }
                        // `first-byte` is an ident, a minus and an ident; `firstbyte` is one.
                        if (self.is_ident("first") && self.next_is_punct("-")) || self.is_ident("firstbyte") {
                            if self.eat_ident("first") {
                                self.eat_punct("-");
                                if !self.eat_ident("byte") {
                                    self.err(self.cur_loc(), "expected `first-byte`");
                                    break;
                                }
                            } else {
                                self.next();
                            }
                            if !self.timeout_part(&mut s.first_byte_ms, "first-byte", loc) {
                                break;
                            }
                            any = true;
                            continue;
                        }
                        if self.eat_ident("stall") {
                            if !self.timeout_part(&mut s.stall_ms, "stall", loc) {
                                break;
                            }
                            any = true;
                            continue;
                        }
                        break;
                    }
                    b.settings = s;
                    if !any && self.d.items().len() == before {
                        self.err(loc, "timeout takes `connect <ms>`, `read <ms>`, `first-byte <ms>`, `stall <ms>`, or several");
                    }
                }
                "retry" => match self.int_value() {
                    Some(n) => {
                        if b.settings.retry.set {
                            self.err(loc, "a block has one retry");
                        }
                        b.settings.retry.put(n, loc);
                    }
                    None => self.skip_item(),
                },
                "redirects" => {
                    if self.eat_ident("off") {
                        if b.settings.redirects.set {
                            self.err(loc, "a block has one redirects");
                        }
                        b.settings.redirects.put(0, loc);
                        continue;
                    }
                    match self.int_value() {
                        Some(n) => {
                            if b.settings.redirects.set {
                                self.err(loc, "a block has one redirects");
                            }
                            b.settings.redirects.put(n, loc);
                        }
                        None => self.skip_item(),
                    }
                }
                "cookies" => match self.on_off() {
                    Some(on) => {
                        if b.settings.cookies.set {
                            self.err(loc, "a block has one cookies");
                        }
                        b.settings.cookies.put(on, loc);
                    }
                    None => self.skip_item(),
                },
                "proxy" => {
                    let mut o = std::mem::take(&mut b.settings.proxy);
                    self.string_setting(&kw, loc, &mut o);
                    b.settings.proxy = o;
                }
                "agent" => {
                    let mut o = std::mem::take(&mut b.settings.agent);
                    self.string_setting(&kw, loc, &mut o);
                    b.settings.agent = o;
                }
                "tls" => {
                    if self.eat_ident("pin") {
                        let Some(v) = self.string_value() else {
                            self.skip_item();
                            continue;
                        };
                        if !b.settings.pins_set {
                            b.settings.pins_set = true;
                            b.settings.pins_loc = loc;
                        }
                        b.settings.pins.push(v);
                        continue;
                    }
                    if self.eat_ident("ca") {
                        let Some(v) = self.string_value() else {
                            self.skip_item();
                            continue;
                        };
                        // The path; sema reads the file and keeps the PEM itself.
                        b.settings.ca_from.put(v, loc);
                        continue;
                    }
                    if self.eat_ident("cleartext") {
                        match self.on_off() {
                            Some(on) => b.settings.cleartext.put(on, loc),
                            None => self.skip_item(),
                        }
                        continue;
                    }
                    self.err(self.cur_loc(), "tls takes `pin \"...\"`, `ca \"...\"` or `cleartext on|off`");
                    self.skip_item();
                }
                "auth" => {
                    if self.eat_ident("bearer") {
                        let Some(v) = self.string_value() else {
                            self.skip_item();
                            continue;
                        };
                        b.settings.auth.put(ReqAuth::Bearer as i32, loc);
                        b.settings.auth_a.put(v, loc);
                        b.settings.auth_b.put(String::new(), loc);
                        continue;
                    }
                    let two = if self.eat_ident("basic") {
                        Some((ReqAuth::Basic, "auth basic takes a user and a password"))
                    } else if self.is_ident("digest") || self.is_ident("any") {
                        let digest = self.cur().text == "digest";
                        self.next();
                        Some(if digest { (ReqAuth::Digest, "auth digest takes a user and a password") } else { (ReqAuth::Any, "auth any takes a user and a password") })
                    } else {
                        None
                    };
                    let Some((kind, msg)) = two else {
                        self.err(self.cur_loc(), "auth is `basic \"user\" \"password\"`, `digest \"user\" \"password\"`, `any \"user\" \"password\"` or `bearer \"token\"`");
                        self.skip_item();
                        continue;
                    };
                    let user = self.string_value();
                    let pass = if user.is_some() { self.string_value() } else { None };
                    let (Some(user), Some(pass)) = (user, pass) else {
                        self.err(loc, msg);
                        self.skip_item();
                        continue;
                    };
                    b.settings.auth.put(kind as i32, loc);
                    b.settings.auth_a.put(user, loc);
                    b.settings.auth_b.put(pass, loc);
                }
                "result" => self.parse_result(b, loc),
                "body" => self.parse_body(b, loc),
                "discard" => {
                    if !self.eat_ident("body") {
                        self.err(self.cur_loc(), "the only thing a block discards is its `body`");
                        self.skip_item();
                        continue;
                    }
                    b.discard.put(true, loc);
                }
                _ => {
                    self.err(loc, format!("\"{kw}\" is not something a request block declares"));
                    self.skip_item();
                }
            }
        }
    }
}

/// Parses a .req's tokens.
pub fn req_parse(toks: &[Token], d: &mut Diags) -> ReqFile {
    Parser { t: toks, d, i: 0 }.run()
}
