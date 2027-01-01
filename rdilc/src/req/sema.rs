//! What a .req means (dil_req_sema.cpp): `use` resolved in order and checked for cycles, an
//! own declaration beating a reused one, required fields, names mangled to identifiers and
//! collisions caught, every {Name} in a template checked against the fields that survived
//! resolution, and each setting checked for the shape dil::net expects. Then req_dump()
//! (`--dump-req`) and the catalog's lookups.
//!
//! The output is the same AST with every block standing on its own: after this pass no
//! block needs to look at another.

use super::ast::*;
use crate::cxx_names::why_reserved;
use crate::emit::is_rust_keyword;
use crate::diag::{Diags, Loc};
use crate::infer_id::infer_id;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

/// How deep a chain of `use` may go.
const MAX_USE_DEPTH: i32 = 8;

const BUILTINS: [&str; 5] = ["id", "now", "cache", "files", "external"];

fn is_builtin(s: &str) -> bool {
    BUILTINS.contains(&s)
}

fn ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// "Apply-X" -> "Apply_X". Anything a C++ identifier cannot hold becomes an underscore, and
/// a leading digit gains one.
fn mangle(s: &str) -> String {
    let mut out: String = s.bytes().map(|c| if ident_char(c) { c as char } else { '_' }).collect();
    if out.is_empty() {
        out = "_".into();
    }
    if out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

fn is_identifier(s: &str) -> bool {
    !s.is_empty() && !s.as_bytes()[0].is_ascii_digit() && s.bytes().all(ident_char)
}

/// The names the generated .req.h/.req.cpp declare themselves (dilc review 2026-10-19 RN-1).
fn reserved_block_name(n: &str) -> Option<&'static str> {
    const NAMES: [&str; 15] =
        ["std", "Result", "AuthKind", "BodyKind", "FieldDesc", "FieldType", "Place", "RequestDesc", "ResultKind", "jmap", "Register", "kAll", "g_register", "kDigestOn", "kPhasesOn"];
    if let Some(w) = NAMES.iter().find(|&&w| w == n) {
        return Some(w);
    }
    // map_<Block>_<n> are the generated mapping functions.
    if n.starts_with("map_") {
        return Some("map_");
    }
    None
}

/// An RFC 7230 token, which is all a header name may be.
fn is_header_name(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))
}

fn place_word(p: ReqPlace) -> &'static str {
    match p {
        ReqPlace::Header => "header",
        ReqPlace::Query => "`param get`",
        ReqPlace::Post => "`param post`",
        ReqPlace::Interp => "`param`",
    }
}

fn has_crlf(s: &str) -> bool {
    s.contains(['\r', '\n'])
}

/// A name as an error can show it: control characters print as their escapes.
fn printable(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\r' => out += "\\r",
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn looks_absolute(url: &str) -> bool {
    match url.find("://") {
        None | Some(0) => false,
        Some(at) => url.as_bytes()[..at].iter().all(|&c| ident_char(c) || c == b'+' || c == b'-' || c == b'.'),
    }
}

fn method_takes_body(m: i32) -> bool {
    m == method::POST || m == method::PUT || m == method::PATCH
}

/// Case-blind ASCII equality.
fn ieq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Everything two declarations of one generated type have to agree on, as one string
/// (dilc review 2026-10-19 RN-6).
fn signature(members: &[ReqMember]) -> String {
    let mut out = String::new();
    for m in members {
        out += req_member_kind_name(m.kind);
        out.push(' ');
        out += &m.name;
        if m.has_default {
            let _ = write!(out, " ={} ", m.def);
        } else {
            out += " ! ";
        }
        if !m.cxx.is_empty() {
            out += if m.native { "native " } else { "own " };
            out += &m.cxx;
            out.push('{');
            out += &signature(&m.members);
            out.push('}');
        }
        out.push(';');
    }
    out
}

struct Sema<'a> {
    f: &'a mut ReqFile,
    d: &'a mut Diags,
    opt: &'a ReqSemaOptions,
    by_name: HashMap<String, usize>,
    /// The structs dilc writes for this file, by name: what each one is made of.
    owned: BTreeMap<String, String>,
    /// The {Name}s the block being checked reads, and the blocks some `use` names.
    named: HashSet<String>,
    reused: HashSet<String>,
}

/// The parts of a block `use request` takes.
#[derive(Default)]
struct Taken {
    fields: Vec<ReqField>,
    settings: ReqSettings,
    base: ReqOpt<String>,
    url: ReqOpt<String>,
    verb: ReqOpt<i32>,
    discard: ReqOpt<bool>,
    body: ReqOpt<i32>,
    body_text: ReqOpt<String>,
    body_type: ReqOpt<String>,
    have_result: bool,
    result: ReqResult,
    result_loc: Loc,
    spec: ReqResultSpec,
}

/// A field of `into` with the same wire name and place is replaced; anything else is
/// appended (dilc review 2026-10-19 RN-13).
fn overlay(into: &mut Vec<ReqField>, f: &ReqField) {
    match into.iter_mut().find(|e| e.wire == f.wire && e.place == f.place) {
        Some(e) => *e = f.clone(),
        None => into.push(f.clone()),
    }
}

/// The other way round from inherit(): a later `use` wins.
fn overlay_settings(into: &mut ReqSettings, from: &ReqSettings) {
    fn take<T: Clone>(into: &mut ReqOpt<T>, from: &ReqOpt<T>) {
        if from.set {
            *into = from.clone();
        }
    }
    take(&mut into.connect_ms, &from.connect_ms);
    take(&mut into.read_ms, &from.read_ms);
    take(&mut into.first_byte_ms, &from.first_byte_ms);
    take(&mut into.stall_ms, &from.stall_ms);
    take(&mut into.retry, &from.retry);
    take(&mut into.redirects, &from.redirects);
    take(&mut into.cookies, &from.cookies);
    take(&mut into.proxy, &from.proxy);
    take(&mut into.agent, &from.agent);
    take(&mut into.auth, &from.auth);
    take(&mut into.auth_a, &from.auth_a);
    take(&mut into.auth_b, &from.auth_b);
    take(&mut into.ca_pem, &from.ca_pem);
    take(&mut into.ca_from, &from.ca_from);
    take(&mut into.cleartext, &from.cleartext);
    if from.pins_set {
        into.pins = from.pins.clone();
        into.pins_set = true;
        into.pins_loc = from.pins_loc;
    }
}

impl Sema<'_> {
    fn run(&mut self) -> bool {
        self.index_blocks();
        for b in &self.f.blocks {
            for u in &b.uses {
                self.reused.insert(u.name.clone());
            }
        }
        for i in 0..self.f.blocks.len() {
            self.resolve(i, 0);
        }
        for i in 0..self.f.blocks.len() {
            let mut b = std::mem::take(&mut self.f.blocks[i]);
            self.check(&mut b);
            self.f.blocks[i] = b;
        }
        // The structs dilc writes go in `namespace <stem>` beside the classes (dilc review
        // 2026-10-19 RN-2). Only when there is a struct.
        if !self.owned.is_empty() && !self.opt.file_ns.is_empty() {
            let first = self.owned.keys().next().expect("not empty").clone();
            let more = if self.owned.len() > 1 { ", ..." } else { "" };
            for b in &self.f.blocks {
                if b.name == self.opt.file_ns {
                    self.d.error(b.loc, format!("\"{}\" is the namespace this file's own structs ({first}{more}) go in, named after the file; call the block something else", b.name));
                }
            }
        }
        !self.d.failed()
    }

    // ---- the block table ----

    fn index_blocks(&mut self) {
        let mut names: HashMap<String, Loc> = HashMap::new();
        let mut ids: HashMap<String, Loc> = HashMap::new();
        for (i, b) in self.f.blocks.iter_mut().enumerate() {
            if !is_identifier(&b.name) {
                self.d.error(b.loc, format!("\"{}\" is a C++ class name, so it has to be an identifier", b.name));
            } else if let Some(why) = why_reserved(&b.name) {
                self.d.error(b.loc, format!("\"{}\" is a C++ class name, and {why} cannot be one; call the block something else", b.name));
            } else if is_rust_keyword(&b.name) {
                self.d.error(b.loc, format!("\"{}\" is a Rust struct's name, and a Rust keyword cannot be one; call the block something else", b.name));
            } else if let Some(r) = reserved_block_name(&b.name) {
                let why = if r == "map_" { "map_... is how dilc names the mapping functions it writes".to_string() } else { format!("\"{r}\" is a name the generated code declares itself") };
                self.d.error(b.loc, format!("\"{}\" is a C++ class name, and {why}; call the block something else", b.name));
            }
            match names.get(&b.name) {
                Some(seen) => self.d.error(b.loc, format!("a block called {} is already declared on line {}", b.name, seen.line)),
                None => {
                    names.insert(b.name.clone(), b.loc);
                }
            }
            self.by_name.insert(b.name.clone(), i);

            // Every block has an id, and it is the registry key.
            let mut inferred = false;
            if !b.has_id {
                b.id = infer_id(&b.name);
                b.id_loc = b.loc;
                b.has_id = true;
                inferred = true;
            }
            match ids.get(&b.id) {
                Some(other) => {
                    let tail = if inferred { format!("; {} has no `id:`, so it got its name's -- an explicit `id:` settles it", b.name) } else { String::new() };
                    self.d.error(b.id_loc, format!("the id \"{}\" is already used on line {}{tail}", b.id, other.line));
                }
                None => {
                    ids.insert(b.id.clone(), b.id_loc);
                }
            }
        }
    }

    // ---- `use` ----

    fn resolve(&mut self, bi: usize, depth: i32) {
        {
            let b = &mut self.f.blocks[bi];
            if b.resolved {
                return;
            }
            if b.resolving {
                let (loc, msg) = (b.loc, format!("{} uses itself, round a chain of `use`", b.name));
                b.resolved = true;
                self.d.error(loc, msg);
                return;
            }
            // The stack, not the language rule: the rule itself is b.chain, below.
            if depth > MAX_USE_DEPTH * 4 {
                let (loc, msg) = (b.loc, format!("a chain of `use` goes too deep to follow at {}", b.name));
                b.resolved = true;
                self.d.error(loc, msg);
                return;
            }
            b.resolving = true;
        }

        let mut t = Taken::default();
        let uses = self.f.blocks[bi].uses.clone();
        for u in &uses {
            let Some(&si) = self.by_name.get(&u.name) else {
                self.d.error(u.loc, format!("there is no block called {} in this file", u.name));
                continue;
            };
            if si == bi {
                let msg = format!("{} cannot use itself", self.f.blocks[bi].name);
                self.d.error(u.loc, msg);
                continue;
            }
            self.resolve(si, depth + 1);
            let src_chain = self.f.blocks[si].chain;
            let b = &mut self.f.blocks[bi];
            if src_chain + 1 > b.chain {
                b.chain = src_chain + 1;
            }
            let src = &self.f.blocks[si];
            for f in &src.fields {
                let is_header = f.place == ReqPlace::Header;
                if (u.kind == ReqUseKind::Headers && !is_header) || (u.kind == ReqUseKind::Params && is_header) {
                    continue;
                }
                let mut copy = f.clone();
                copy.from = if f.from.is_empty() { src.name.clone() } else { f.from.clone() };
                overlay(&mut t.fields, &copy);
            }
            if u.kind != ReqUseKind::Request {
                continue; // headers / params take the fields and nothing else
            }
            overlay_settings(&mut t.settings, &src.settings);
            if src.base.set {
                t.base = src.base.clone();
            }
            if src.url.set {
                t.url = src.url.clone();
            }
            if src.verb.set {
                t.verb = src.verb.clone();
            }
            if src.discard.set {
                t.discard = src.discard.clone();
            }
            if src.body.set {
                // A body comes whole.
                t.body = src.body.clone();
                t.body_text = src.body_text.clone();
                t.body_type = src.body_type.clone();
            }
            if src.has_result {
                // Exactly one result, so a reused one is replaced, mapping and all.
                t.have_result = true;
                t.result = src.result;
                t.result_loc = src.result_loc;
                t.spec = src.res.clone();
            }
        }

        let b = &mut self.f.blocks[bi];
        // Two declarations INSIDE one block are a mistake, not an overlay.
        let mut own: HashMap<&str, Loc> = HashMap::new();
        for f in &b.fields {
            if f.wire.is_empty() {
                continue; // "a field needs a name" is check()'s to say
            }
            match own.get(f.wire.as_str()) {
                Some(at) => self.d.error(f.loc, format!("two fields of {} write \"{}\": this one and the one on line {}", b.name, f.wire, at.line)),
                None => {
                    own.insert(&f.wire, f.loc);
                }
            }
        }
        // The block's own, over everything reused.
        for f in &b.fields {
            overlay(&mut t.fields, f);
        }
        b.fields = t.fields;
        b.settings.inherit(&t.settings);
        b.base.inherit(&t.base);
        b.url.inherit(&t.url);
        b.verb.inherit(&t.verb);
        b.discard.inherit(&t.discard);
        if !b.body.set && t.body.set {
            b.body = t.body;
            b.body_text = t.body_text;
            b.body_type = t.body_type;
        }
        if !b.has_result && t.have_result {
            b.has_result = true;
            b.result = t.result;
            b.result_loc = t.result_loc;
            b.res = t.spec;
        }
        b.resolving = false;
        b.resolved = true;
    }

    // ---- what a resolved block has to hold ----

    /// Every {Name} in `tmpl`, checked against this block's fields and the builtins.
    fn check_template(&mut self, b: &ReqBlock, tmpl: &str, loc: Loc, what: &str) {
        let s = tmpl.as_bytes();
        let mut i = 0;
        while i < s.len() {
            if s[i] == b'{' && i + 1 < s.len() && s[i + 1] == b'{' {
                i += 2;
                continue;
            }
            if s[i] == b'}' && i + 1 < s.len() && s[i + 1] == b'}' {
                i += 2;
                continue;
            }
            if s[i] != b'{' {
                i += 1;
                continue;
            }
            let Some(close) = tmpl[i..].find('}').map(|c| c + i) else {
                self.d.error(loc, format!("the {what} has a {{ that is never closed"));
                return;
            };
            let name = &tmpl[i + 1..close];
            i = close + 1;
            if is_builtin(name) {
                continue;
            }
            self.named.insert(name.into());
            match b.fields.iter().find(|c| c.wire == name) {
                None => self.d.error(loc, format!("{{{name}}} in the {what} is neither a field of {} nor one of the builtins {{id}} {{now}} {{cache}} {{files}} {{external}}", b.name)),
                Some(f) if f.ty == ReqType::StringList => self.d.error(loc, format!("{{{name}}} in the {what} is a list<string>, which has no single value to put there")),
                Some(_) => {}
            }
        }
    }

    // ---- the result ----

    /// A JSON Pointer, as RFC 6901 writes one.
    fn check_pointer(&mut self, p: &str, loc: Loc, what: &str) {
        if p.is_empty() {
            return;
        }
        let s = p.as_bytes();
        if s[0] != b'/' {
            self.d.error(loc, format!("a path is a JSON Pointer, so it starts with a / : \"{p}\" ({what})"));
            return;
        }
        for i in 0..s.len() {
            if s[i] == b'~' && (i + 1 >= s.len() || (s[i + 1] != b'0' && s[i + 1] != b'1')) {
                self.d.error(loc, format!("in a path, ~ escapes ~0 for a ~ and ~1 for a / : \"{p}\""));
            }
        }
    }

    /// One mapped type: its `type` line, then its members, then the types nested inside.
    fn check_map_type(&mut self, native: bool, cxx: &str, members: &mut [ReqMember], loc: Loc, what: &str) {
        if cxx.is_empty() {
            self.d.error(loc, format!("{what} names no type; say `type native \"app::Person\"` for a class the app already has, or `type \"Person\"` for one dilc should write"));
        } else if !native {
            // dilc writes this one, so its name is a C++ identifier and two different structs
            // may not share it.
            if !is_identifier(cxx) {
                self.d.error(loc, format!("\"{cxx}\" is a struct dilc writes, so it has to be an identifier; `type native \"{cxx}\"` is how a class the app already has is named"));
            } else if let Some(why) = why_reserved(cxx) {
                self.d.error(loc, format!("\"{cxx}\" is a struct dilc writes, and {why} cannot name one"));
            } else if is_rust_keyword(cxx) {
                self.d.error(loc, format!("\"{cxx}\" is a struct rdilc writes, and a Rust keyword cannot name one"));
            } else if cxx == "std" || cxx == "dil" {
                self.d.error(loc, format!("\"{cxx}\" is a struct dilc writes, and that name would shadow the {cxx}:: namespace every generated file uses"));
            } else {
                let sig = signature(members);
                match self.owned.get(cxx) {
                    None => {
                        self.owned.insert(cxx.into(), sig);
                    }
                    Some(s) if *s != sig => self.d.error(loc, format!("two different structs are both called \"{cxx}\"; dilc writes one type per name")),
                    Some(_) => {}
                }
            }
        }
        if members.is_empty() {
            let t = if cxx.is_empty() { "a type" } else { cxx };
            self.d.error(loc, format!("{what} maps into {t} but names no member, so nothing would be read out of the answer"));
        }
        let mut seen: HashMap<String, Loc> = HashMap::new();
        for m in members.iter_mut() {
            if m.name.is_empty() {
                self.d.error(m.loc, "a member needs a name");
                continue;
            }
            if !is_identifier(&m.name) {
                self.d.error(m.loc, format!("\"{}\" is the member it is written to, so it has to be an identifier; `path` is where it comes from", m.name));
            } else if let Some(why) = why_reserved(&m.name) {
                self.d.error(
                    m.loc,
                    format!("\"{}\" is the member it is written to, and {why} cannot name one; call the member something else and say `path` for where it comes from", m.name),
                );
            } else if is_rust_keyword(&m.name) {
                self.d.error(
                    m.loc,
                    format!("\"{}\" is the member it is written to, and a Rust keyword cannot name one; call the member something else and say `path` for where it comes from", m.name),
                );
            }
            match seen.get(&m.name) {
                Some(other) => self.d.error(m.loc, format!("\"{}\" is already a member, on line {}", m.name, other.line)),
                None => {
                    seen.insert(m.name.clone(), m.loc);
                }
            }
            if !m.has_path {
                m.path = format!("/{}", m.name);
            }
            let (p, l, n) = (m.path.clone(), m.loc, m.name.clone());
            self.check_pointer(&p, l, &n);
            let nested = m.kind == ReqMemberKind::Object || m.kind == ReqMemberKind::ObjectList;
            if !nested && !m.param.is_empty() {
                self.d.error(m.loc, format!("\"{}\" is a {}, which takes no <type>", m.name, req_member_kind_name(m.kind)));
            }
            if nested {
                if !m.param.is_empty() && !m.cxx.is_empty() && m.param != m.cxx {
                    self.d.error(m.loc, format!("\"{}\" is declared {}<{}> but its block says the type is {}", m.name, req_member_kind_name(m.kind), m.param, m.cxx));
                }
                let (native, cxx) = (m.native, m.cxx.clone());
                self.check_map_type(native, &cxx, &mut m.members, m.loc, &format!("the member \"{}\"", m.name));
            }
        }
    }

    fn check_result(&mut self, b: &mut ReqBlock) {
        let array = b.result == ReqResult::JsonArray || b.result == ReqResult::JsonModel;
        let typed = array || b.result == ReqResult::JsonObject;
        let r = &mut b.res;
        if !typed {
            if !r.model.is_empty() {
                self.d.error(r.model_loc, "`into model` maps a json array; this result is not one");
            }
            if !r.key.is_empty() {
                self.d.error(r.key_loc, "`key` merges the rows of a json array; this result is not one");
            }
            return;
        }
        if r.has_path {
            let p = r.path.clone();
            self.check_pointer(&p, b.result_loc, "the result's path");
        } else if b.result == ReqResult::JsonObject {
            r.path.clear(); // the document itself
        }
        let (native, cxx) = (r.native, r.cxx.clone());
        self.check_map_type(native, &cxx, &mut r.members, b.result_loc, &format!("the result of {}", b.name));
        if !array && !r.key.is_empty() {
            self.d.error(r.key_loc, "`key` merges the rows of a json array; this result is an object");
        }
        if !r.key.is_empty() {
            if r.model.is_empty() {
                self.d.error(r.key_loc, "`key` says how rows already in a model are matched up with the answer's, so it needs an `into model`");
            } else {
                match r.members.iter().rev().find(|m| m.name == r.key) {
                    None => self.d.error(r.key_loc, format!("\"{}\" is not a member of {}, so there is nothing to merge by", r.key, r.cxx)),
                    Some(k) if matches!(k.kind, ReqMemberKind::Object | ReqMemberKind::ObjectList | ReqMemberKind::StringList) => self.d.error(
                        r.key_loc,
                        format!("\"{}\" is a {}, and a key is a single value rows can be compared by", r.key, req_member_kind_name(k.kind)),
                    ),
                    Some(_) => {}
                }
            }
        }
    }

    fn check(&mut self, b: &mut ReqBlock) {
        self.named.clear();
        self.check_block(b);
        // A `param` with no place reaches the wire only through a {Name}: one that no
        // template of a sent block names is set and never sent.
        if b.url.set && !self.reused.contains(&b.name) {
            for f in &b.fields {
                if f.place == ReqPlace::Interp && f.from.is_empty() && !f.wire.is_empty() && !self.named.contains(&f.wire) {
                    self.d.warn(
                        f.loc,
                        format!("\"{}\" is declared `param` alone, so only {{{}}} sends it, and no template of {} names it: it is set and never sent", f.wire, f.wire, b.name),
                    );
                }
            }
        }
    }

    fn check_block(&mut self, b: &mut ReqBlock) {
        // A chain of `use` is capped, on the chain rather than on the recursion.
        if b.chain > MAX_USE_DEPTH {
            self.d.error(b.loc, format!("a chain of `use` goes {} deep at {}, and {MAX_USE_DEPTH} is the most", b.chain, b.name));
        }

        // ---- fields ----
        let mut setters: HashMap<String, usize> = HashMap::new();
        let mut wires: HashMap<String, usize> = HashMap::new();
        for i in 0..b.fields.len() {
            let f = &b.fields[i];
            let (loc, wire) = (f.loc, f.wire.clone());
            if wire.is_empty() {
                self.d.error(loc, "a field needs a name");
                continue;
            }
            if is_builtin(&wire) {
                self.d.error(loc, format!("\"{wire}\" is the name of a builtin, so {{{wire}}} could never mean this field; call it something else"));
            }
            // A header's name goes on its line exactly as written, so it has to be a token.
            if f.place == ReqPlace::Header && !is_header_name(&wire) {
                self.d.error(loc, format!("\"{}\" is not a header name: a header name is made of letters, digits and !#$%&'*+-.^_`|~, with no spaces and no ':'", printable(&wire)));
            } else if has_crlf(&wire) {
                self.d.error(loc, format!("\"{}\" has a CR or LF in it, and a field's name cannot", printable(&wire)));
            }
            if !f.as_.is_empty() && !is_identifier(&f.as_) {
                self.d.error(loc, format!("`as {}` names a setter, so it has to be an identifier", f.as_));
            }
            let setter = if f.as_.is_empty() { mangle(&wire) } else { f.as_.clone() };
            b.fields[i].setter = setter.clone();
            let f = &b.fields[i];

            // One wire name in two places: refused whatever `as` says.
            if let Some(&ti) = wires.get(&wire) {
                let twin = &b.fields[ti];
                let from_of = |x: &ReqField| if x.from.is_empty() { String::new() } else { format!(" (from {})", x.from) };
                self.d.error(
                    loc,
                    format!(
                        "\"{wire}\" is declared as a {}{} and as a {}{} in {}; a field of another place does not replace it, so rename one",
                        place_word(f.place),
                        from_of(f),
                        place_word(twin.place),
                        from_of(twin),
                        b.name
                    ),
                );
                continue;
            }
            wires.insert(wire.clone(), i);
            match setters.get(&setter) {
                Some(&ci) => self.d.error(loc, format!("\"{wire}\" and \"{}\" both become set_{setter}(); name one of them with `as`", b.fields[ci].wire)),
                None => {
                    setters.insert(setter.clone(), i);
                }
            }
            if f.ty == ReqType::StringList && f.place == ReqPlace::Header && f.has_default {
                self.d.warn(loc, format!("\"{wire}\" is a list<string> header, so it is sent once per value"));
            }
            if f.ty == ReqType::File && f.place != ReqPlace::Post {
                self.d.error(loc, format!("\"{wire}\" is a file, and a file goes in the body: declare it `param post file`"));
            }
            if f.ty == ReqType::StringList && f.place == ReqPlace::Interp {
                self.d.error(
                    loc,
                    format!(
                        "\"{wire}\" is declared `param` alone, so only {{{wire}}} could read it, and a list<string> has no single value to put there: an interpolation-only field cannot be a list; declare it `param get` or `param post`"
                    ),
                );
            }
            if f.raw && (f.place != ReqPlace::Interp || f.ty != ReqType::String) {
                self.d.error(loc, format!("\"{wire}\" is raw, and only an interpolation-only string can be: declare it `param raw string`"));
            }
            if f.has_default {
                // A default may reach a header line (dilc review pass 2, 2026-10-18).
                let crlf = has_crlf(&f.def) || f.def_list.iter().any(|s| has_crlf(s));
                if crlf {
                    self.d.error(loc, format!("the default of \"{}\" holds a CR or LF, which would end a header line early and start another; write the value without them", printable(&wire)));
                }
                let (ty, def, list) = (f.ty, f.def.clone(), f.def_list.clone());
                if ty == ReqType::String || ty == ReqType::File {
                    self.check_template(b, &def, loc, "default");
                }
                for one in &list {
                    self.check_template(b, one, loc, "default");
                }
            }
        }

        // ---- where it goes ----
        if b.base.set {
            let v = b.base.v.clone();
            self.check_template(b, &v, b.base.loc, "base");
            // Everything after a '#' is a fragment, which the transport drops.
            if v.contains('#') {
                self.d.error(b.base.loc, format!("\"{v}\" has a '#': a fragment never reaches the server; drop everything from '#'"));
            }
            if !looks_absolute(&v) && !v.contains('{') {
                self.d.error(b.base.loc, format!("a base is an absolute URL: {v}"));
            }
        }
        if b.url.set {
            let v = b.url.v.clone();
            self.check_template(b, &v, b.url.loc, "url");
            if v.contains('#') {
                self.d.error(b.url.loc, format!("\"{v}\" has a '#': a fragment never reaches the server; drop everything from '#'"));
            }
            let templated = v.starts_with('{');
            if !b.base.set && !templated && !looks_absolute(&v) {
                self.d.error(b.url.loc, format!("\"{v}\" is relative and {} declares no base to resolve it against", b.name));
            }
        } else if b.has_result {
            self.d.warn(b.result_loc, format!("{} declares a result but no url, so there is nothing to send and nothing to map", b.name));
        }

        // ---- the verb and the body ----
        let m = if b.verb.set { b.verb.v } else { method::GET };
        let has_post = b.fields.iter().any(|f| f.place == ReqPlace::Post);
        let body = if b.body.set { ReqBody::from_i32(b.body.v) } else { ReqBody::Form };
        let has_file = b.fields.iter().any(|f| f.ty == ReqType::File);
        // A block with no url is never sent (dilc review 2026-10-19 RN-14).
        let sent = b.url.set;
        if sent && has_post && !method_takes_body(m) {
            self.d.error(if b.verb.set { b.verb.loc } else { b.loc }, format!("{} has a `param post` but its verb is {}, which carries no body", b.name, req_method_name(m)));
        }
        if sent && b.body.set && !method_takes_body(m) {
            self.d.error(b.body.loc, format!("{} declares a body but its verb is {}, which carries none", b.name, req_method_name(m)));
        }
        // raw and file are the whole body, so a post param has nowhere to go.
        if sent && has_post && (body == ReqBody::Raw || body == ReqBody::File) {
            self.d.error(b.body.loc, format!("{} has a `param post`, but `body {}` is the whole body, so there is nowhere to put it", b.name, req_body_name(body)));
        }
        if sent && has_file && body != ReqBody::Multipart {
            self.d.error(if b.body.set { b.body.loc } else { b.loc }, format!("{} has a `file` field, which is a part of a multipart body; add `body multipart`", b.name));
        }
        // A body writes its own Content-Type (dilc review 2026-10-19 RN-5).
        if sent && (b.body.set || has_post) && method_takes_body(m) {
            for f in &b.fields {
                if f.place == ReqPlace::Header && ieq(&f.wire, "Content-Type") {
                    let from = if f.from.is_empty() { String::new() } else { format!(" (the header comes from {})", f.from) };
                    let q = if body == ReqBody::Raw || body == ReqBody::File { " \"...\"" } else { "" };
                    let bn = req_body_name(body);
                    self.d.error(f.loc, format!("\"{}\" is written by `body {bn}` itself{from}, which would replace this header; say the type as `body {bn}{q} type \"...\"` instead", f.wire));
                }
            }
        }
        // The multipart boundary is the runtime's.
        if b.body_type.set && body == ReqBody::Multipart && b.body_type.v.contains("boundary") {
            self.d.error(b.body_type.loc, "a multipart body's boundary is chosen when it is sent and added to the type; write the type without `boundary=`");
        }
        // HEAD's answer has no body (dilc review 2026-10-19 RN-21).
        if sent && b.has_result && b.result != ReqResult::None && m == method::HEAD {
            self.d.error(
                b.result_loc,
                format!("{} is a HEAD request, whose answer carries no body, so a `result` could never be read; drop it -- the status and headers come back without one", b.name),
            );
        }
        if b.body_text.set {
            let v = b.body_text.v.clone();
            self.check_template(b, &v, b.body_text.loc, "body");
            if v.is_empty() {
                self.d.error(b.body_text.loc, format!("a `body {}` needs something to send", req_body_name(body)));
            }
        }

        // ---- the settings ----
        {
            let s = &b.settings;
            if s.connect_ms.set && s.connect_ms.v < 0 {
                self.d.error(s.connect_ms.loc, "a connect timeout is a count of milliseconds, or 0 for no limit");
            }
            if s.read_ms.set && s.read_ms.v < 0 {
                self.d.error(s.read_ms.loc, "a read timeout is a count of milliseconds, or 0 for no limit");
            }
            if s.first_byte_ms.set && s.first_byte_ms.v < 0 {
                self.d.error(s.first_byte_ms.loc, "a first-byte timeout is a count of milliseconds, or 0 for the read timeout");
            }
            if s.stall_ms.set && s.stall_ms.v < 0 {
                self.d.error(s.stall_ms.loc, "a stall timeout is a count of milliseconds, or 0 for the read timeout");
            }
            if s.retry.set && !(0..=16).contains(&s.retry.v) {
                self.d.error(s.retry.loc, "retry takes 0 to 16 extra attempts");
            }
            if s.redirects.set && !(0..=32).contains(&s.redirects.v) {
                self.d.error(s.redirects.loc, "redirects takes 0 (off) to 32");
            }
        }
        if b.settings.auth.set {
            let s = b.settings.clone();
            let bearer = s.auth.v == ReqAuth::Bearer as i32;
            // These land on the Authorization line.
            if has_crlf(&s.auth_a.v) || has_crlf(&s.auth_b.v) {
                let what = if bearer { "the bearer token" } else { "an auth value" };
                self.d.error(s.auth_a.loc, format!("{what} holds a CR or LF, which would end the Authorization line early and start another"));
            }
            self.check_template(b, &s.auth_a.v, s.auth_a.loc, if bearer { "bearer token" } else { "auth user" });
            if !bearer {
                self.check_template(b, &s.auth_b.v, s.auth_b.loc, "auth password");
            }
        }
        let s = &b.settings;
        // Two more literals that are header values on the wire.
        if s.agent.set && has_crlf(&s.agent.v) {
            self.d.error(s.agent.loc, "an agent is the User-Agent header's value, and a CR or LF in it would end the line early and start another");
        }
        if b.body_type.set && has_crlf(&b.body_type.v) {
            self.d.error(b.body_type.loc, "a body's `type` is the Content-Type header's value, and a CR or LF in it would end the line early and start another");
        }
        // ...and a file part's `type` is its part's Content-Type line (RN-10).
        for f in &b.fields {
            if !f.ctype.is_empty() && has_crlf(&f.ctype) {
                self.d.error(
                    f.loc,
                    format!("the `type` of \"{}\" is its part's Content-Type line, and a CR or LF in it would end the line early and start another", printable(&f.wire)),
                );
            }
        }
        // agent and proxy are sent as written: a {Name} there is not interpolated.
        if s.agent.set && s.agent.v.contains('{') {
            self.d.warn(s.agent.loc, format!("an agent is sent exactly as written, so \"{}\" is not a template and its {{ }} stay as they are", s.agent.v));
        }
        if s.proxy.set && s.proxy.v.contains('{') {
            self.d.warn(s.proxy.loc, format!("a proxy is used exactly as written, so \"{}\" is not a template and its {{ }} stay as they are", s.proxy.v));
        }
        for pin in &s.pins {
            if !pin.starts_with("sha256/") && !pin.starts_with("cert-sha256/") {
                self.d.error(s.pins_loc, format!("a pin is \"sha256/<base64>\" or \"cert-sha256/<base64>\": {pin}"));
            }
        }

        // ---- the result ----
        if b.result == ReqResult::File {
            let (dir, name) = (b.res.file_dir.clone(), b.res.file_name.clone());
            self.check_template(b, &dir, b.result_loc, "file result directory");
            self.check_template(b, &name, b.result_loc, "file result name");
            if name.is_empty() {
                self.d.error(b.result_loc, "a file result needs a name to write under");
            }
            if b.discard.set && b.discard.v {
                self.d.warn(b.result_loc, "a file result never holds the body in memory, so `discard body` has nothing to discard");
            }
        } else if b.has_result {
            self.check_result(b);
        }

        // The certificate is read here and carried as bytes.
        let s = &mut b.settings;
        if s.ca_from.set && !s.ca_pem.set {
            let path = if self.opt.dir.is_empty() { s.ca_from.v.clone() } else { format!("{}/{}", self.opt.dir, s.ca_from.v) };
            match std::fs::read(&path) {
                Err(_) => self.d.error(s.ca_from.loc, format!("cannot read the certificate {path}")),
                Ok(bytes) => {
                    let l = s.ca_from.loc;
                    s.ca_pem.put(crate::loader::source_text(&bytes), l);
                }
            }
        }
    }
}

/// `use` resolution, required fields, mangling collisions, interpolation names, and
/// everything else that can be said before a line of C++ is written. False means the
/// diagnostics say why.
pub fn req_analyze(f: &mut ReqFile, d: &mut Diags, opt: &ReqSemaOptions) -> bool {
    Sema { f, d, opt, by_name: HashMap::new(), owned: BTreeMap::new(), named: HashSet::new(), reused: HashSet::new() }.run()
}

// ---- --dump-req ----

fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        if c == '\n' {
            out += "\\n";
            continue;
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// A mapped type, as the .req would have written it once `path` has been filled in and
/// `use` applied.
fn dump_map(o: &mut String, native: bool, cxx: &str, members: &[ReqMember], depth: usize) {
    let pad = " ".repeat(depth * 4);
    let _ = writeln!(o, "{pad}type {}{}", if native { "native " } else { "" }, quoted(cxx));
    for m in members {
        let _ = write!(o, "{pad}member {}", req_member_kind_name(m.kind));
        if !m.cxx.is_empty() {
            let _ = write!(o, "<{}>", m.cxx);
        }
        let _ = write!(o, " {} path {}", quoted(&m.name), quoted(&m.path));
        let nested = m.kind == ReqMemberKind::Object || m.kind == ReqMemberKind::ObjectList;
        if m.omit {
            *o += ": null";
        } else if m.has_default {
            let v = if m.kind == ReqMemberKind::String { quoted(&m.def) } else { m.def.clone() };
            let _ = write!(o, ": {v}");
        } else if !nested {
            *o += "   // required";
        }
        if nested {
            *o += " {\n";
            dump_map(o, m.native, &m.cxx, &m.members, depth + 1);
            let _ = write!(o, "{pad}}}");
        }
        o.push('\n');
    }
}

/// The resolved file, printed back as a .req: `dilc --dump-req`.
pub fn req_dump(f: &ReqFile) -> String {
    let mut o = String::from("// Every block as it stands after `use` has been resolved: what dilc\n// actually compiles, and what the device's descriptor will say.\n");
    for b in &f.blocks {
        let _ = write!(o, "\n{} {{\n", b.name);
        let _ = writeln!(o, "    id: {}", b.id);
        if b.base.set {
            let _ = writeln!(o, "    base    {}", quoted(&b.base.v));
        }
        if b.url.set {
            let _ = writeln!(o, "    url     {}", quoted(&b.url.v));
        } else {
            o += "    // no url: this block cannot be sent\n";
        }
        let m = if b.verb.set { b.verb.v } else { method::GET };
        let _ = writeln!(o, "    verb    {}", req_method_name(m));
        let s = &b.settings;
        if s.connect_ms.set || s.read_ms.set || s.first_byte_ms.set || s.stall_ms.set {
            o += "    timeout";
            if s.connect_ms.set {
                let _ = write!(o, " connect {}", s.connect_ms.v);
            }
            if s.read_ms.set {
                let _ = write!(o, " read {}", s.read_ms.v);
            }
            if s.first_byte_ms.set {
                let _ = write!(o, " first-byte {}", s.first_byte_ms.v);
            }
            if s.stall_ms.set {
                let _ = write!(o, " stall {}", s.stall_ms.v);
            }
            o.push('\n');
        }
        let on = |v: bool| if v { "on" } else { "off" };
        if s.retry.set {
            let _ = writeln!(o, "    retry     {}", s.retry.v);
        }
        if s.redirects.set {
            let _ = writeln!(o, "    redirects {}", s.redirects.v);
        }
        if s.cookies.set {
            let _ = writeln!(o, "    cookies   {}", on(s.cookies.v));
        }
        if s.proxy.set {
            let _ = writeln!(o, "    proxy     {}", quoted(&s.proxy.v));
        }
        if s.agent.set {
            let _ = writeln!(o, "    agent     {}", quoted(&s.agent.v));
        }
        if s.cleartext.set {
            let _ = writeln!(o, "    tls cleartext {}", on(s.cleartext.v));
        }
        for p in &s.pins {
            let _ = writeln!(o, "    tls pin   {}", quoted(p));
        }
        if s.ca_from.set {
            // the PEM's size in bytes, as dilc's std::string counts it
            let what = if s.ca_pem.set { format!("{} bytes, embedded", crate::loader::source_bytes(&s.ca_pem.v).len()) } else { "not read".into() };
            let _ = writeln!(o, "    tls ca    {}   // {what}", quoted(&s.ca_from.v));
        }
        if s.auth.set {
            if s.auth.v == ReqAuth::Bearer as i32 {
                let _ = writeln!(o, "    auth bearer {}", quoted(&s.auth_a.v));
            } else {
                let k = if s.auth.v == ReqAuth::Digest as i32 {
                    "digest "
                } else if s.auth.v == ReqAuth::Any as i32 {
                    "any    "
                } else {
                    "basic  "
                };
                let _ = writeln!(o, "    auth {k}{} {}", quoted(&s.auth_a.v), quoted(&s.auth_b.v));
            }
        }
        if b.discard.set && b.discard.v {
            o += "    discard body\n";
        }
        if b.body.set {
            let _ = write!(o, "    body      {}", req_body_name(ReqBody::from_i32(b.body.v)));
            if b.body_text.set {
                let _ = write!(o, " {}", quoted(&b.body_text.v));
            }
            if b.body_type.set {
                let _ = write!(o, " type {}", quoted(&b.body_type.v));
            }
            o.push('\n');
        }
        for fd in &b.fields {
            o += "    ";
            o += if fd.place == ReqPlace::Header { "header" } else { "param " };
            match fd.place {
                ReqPlace::Query => o += " get ",
                ReqPlace::Post => o += " post",
                ReqPlace::Interp => o += if fd.raw { " raw " } else { "     " },
                ReqPlace::Header => {}
            }
            let _ = write!(o, " {} {}", req_type_name(fd.ty), quoted(&fd.wire));
            if !fd.ctype.is_empty() {
                let _ = write!(o, " type {}", quoted(&fd.ctype));
            }
            if fd.omit {
                o += ": null";
            } else if fd.has_default {
                o += ": ";
                if fd.ty == ReqType::StringList {
                    let items: Vec<String> = fd.def_list.iter().map(|s| quoted(s)).collect();
                    let _ = write!(o, "[{}]", items.join(", "));
                } else if fd.ty == ReqType::String {
                    o += &quoted(&fd.def);
                } else {
                    o += &fd.def;
                }
            }
            if !fd.as_.is_empty() {
                let _ = write!(o, " as {}", fd.as_);
            }
            let _ = write!(o, "   // set_{}()", fd.setter);
            if !fd.from.is_empty() {
                let _ = write!(o, ", from {}", fd.from);
            }
            if !fd.has_default && !fd.omit {
                o += ", required";
            }
            o.push('\n');
        }
        match b.result {
            ReqResult::None => {}
            ReqResult::Text => o += "    result string\n",
            ReqResult::Bytes => o += "    result bytearray\n",
            ReqResult::Json => o += "    result json object\n",
            ReqResult::File => {
                let _ = writeln!(o, "    result file {} {}", quoted(&b.res.file_dir), quoted(&b.res.file_name));
            }
            ReqResult::JsonObject => {
                o += "    result json object {\n";
                dump_map(&mut o, b.res.native, &b.res.cxx, &b.res.members, 2);
                o += "    }\n";
            }
            ReqResult::JsonArray | ReqResult::JsonModel => {
                o += "    result json array";
                if b.res.has_path {
                    let _ = write!(o, " path {}", quoted(&b.res.path));
                }
                if b.result == ReqResult::JsonModel {
                    let _ = write!(o, " into model {}", quoted(&b.res.model));
                }
                if !b.res.key.is_empty() {
                    let _ = write!(o, " key {}", quoted(&b.res.key));
                }
                o += " {\n";
                dump_map(&mut o, b.res.native, &b.res.cxx, &b.res.members, 2);
                o += "    }\n";
            }
        }
        o += "}\n";
    }
    o
}

// ---- the catalog a .dil is compiled against ----

/// A field of a resolved block, by the name a .dil writes: the setter's.
pub fn req_field_by_setter<'b>(b: &'b ReqBlock, name: &str) -> Option<&'b ReqField> {
    b.fields.iter().find(|f| f.setter == name)
}

/// Every setter, for "did you mean".
pub fn req_field_names(b: &ReqBlock) -> Vec<String> {
    b.fields.iter().map(|f| f.setter.clone()).collect()
}

/// What a .dil can read out of a result: the scalar members of a mapped object, and the
/// one or two plain names the other forms carry.
pub fn req_result_reads(b: &ReqBlock) -> Vec<ReqResultRead> {
    let plain = |n: &str, t: ReqType, cxx: &str| ReqResultRead { name: n.into(), ty: t, cxx: cxx.into(), member: false };
    match b.result {
        ReqResult::Text => vec![plain("text", ReqType::String, "text")],
        // The bytes themselves are not a type DIL has; how many there are is.
        ReqResult::Bytes => vec![plain("length", ReqType::Int, "bytes.size()")],
        ReqResult::File => vec![plain("path", ReqType::String, "path"), plain("filename", ReqType::String, "filename")],
        ReqResult::JsonArray => vec![plain("count", ReqType::Int, "rows.size()")],
        ReqResult::JsonModel => vec![plain("count", ReqType::Int, "row_count")],
        ReqResult::JsonObject => b
            .res
            .members
            .iter()
            .filter_map(|m| {
                let ty = match m.kind {
                    ReqMemberKind::String => ReqType::String,
                    ReqMemberKind::Int => ReqType::Int,
                    ReqMemberKind::Real => ReqType::Real,
                    ReqMemberKind::Bool => ReqType::Bool,
                    _ => return None,
                };
                Some(ReqResultRead { name: m.name.clone(), ty, cxx: m.name.clone(), member: true })
            })
            .collect(),
        ReqResult::None | ReqResult::Json => Vec::new(),
    }
}
