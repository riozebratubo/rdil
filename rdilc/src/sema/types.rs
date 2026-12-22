//! What types are and how they meet (dil_sema.cpp 38267..38716): the builtin struct tests,
//! persistable(), the regexp types and literals, compatible(), unify(),
//! require_assignable() and reject_percent().

use super::builtins::BUILTIN_BASE;
use super::declare::{item_handle, struct_decl, struct_type};
use super::env::Env;
use super::run::Sema;
use crate::ast::*;
use crate::diag::Loc;
use crate::parser::{type_is_number, type_name};
use std::collections::BTreeMap;

/// A builtin struct's name, when `t` is one.
fn builtin_struct_name(t: &Type) -> Option<&'static str> {
    if t.kind != TypeKind::Struct {
        return None;
    }
    let s = t.st?;
    super::builtins::builtin_struct(s).map(|d| d.name.as_str())
}

pub fn builtin_named(t: &Type, name: &str) -> bool {
    builtin_struct_name(t) == Some(name)
}

/// dilc's tests read `t.st->builtin && t.st->name == ...`; a regex literal's own regexp and
/// RegexMatch (in File::regex_structs) are builtin too, so they are asked through the File.
pub fn builtin_named_in(f: &File, t: &Type, name: &str) -> bool {
    t.kind == TypeKind::Struct && t.st.is_some_and(|s| {
        let d = struct_decl(f, s);
        d.builtin && d.name == name
    })
}

pub fn is_date(f: &File, t: &Type) -> bool {
    builtin_named_in(f, t, "date")
}

pub fn is_canvas_ctx(f: &File, t: &Type) -> bool {
    builtin_named_in(f, t, "canvasctx")
}

pub fn is_regexp(f: &File, t: &Type) -> bool {
    builtin_named_in(f, t, "regexp")
}

pub fn is_regex_match(f: &File, t: &Type) -> bool {
    builtin_named_in(f, t, "RegexMatch")
}

pub fn persistable(f: &File, t: &Type) -> bool {
    let mut chain = Vec::new();
    persistable_in(f, t, &mut chain)
}

fn persistable_in(f: &File, t: &Type, chain: &mut Vec<StructId>) -> bool {
    match t.kind {
        TypeKind::Bool | TypeKind::Int | TypeKind::Real | TypeKind::String | TypeKind::Color | TypeKind::Enum => true,
        TypeKind::List => t.elem.as_ref().is_some_and(|e| persistable_in(f, e, chain)),
        TypeKind::Struct => {
            let Some(st) = t.st else { return false };
            let d = struct_decl(f, st);
            if d.builtin || d.native || chain.contains(&st) {
                return false;
            }
            chain.push(st);
            let mut ok = true;
            for x in &d.fields {
                ok = ok && persistable_in(f, &x.ty, chain);
            }
            chain.pop();
            ok
        }
        _ => false,
    }
}

/// Whether `e` is a string written out whole: no interpolation, so its text is known now.
/// RegExp("...") of one compiles like a literal.
pub fn plain_string(e: &Expr) -> bool {
    e.kind == ExprKind::StringLit && !e.op.starts_with('/')
}

pub fn compatible(a: &Type, b: &Type) -> bool {
    if a == b {
        return true;
    }
    // Any handle compares with an Item one: the same instance or not.
    if a.kind == TypeKind::Handle && b.kind == TypeKind::Handle {
        return (a.comp.is_none() && a.tmpl.is_none()) || (b.comp.is_none() && b.tmpl.is_none());
    }
    type_is_number(a) && type_is_number(b)
}

/// A literal pattern that names its groups has its own `regexp` and `RegexMatch`
/// declarations (in File::regex_structs); these are this analysis's lookups of them.
#[derive(Default)]
pub struct RegexDecls {
    /// a literal's regexp -> its RegexMatch
    pub match_of: BTreeMap<StructId, StructId>,
    /// "flags/pattern" -> its regexp
    pub regexp_of: BTreeMap<String, StructId>,
}

impl Sema<'_> {
    pub fn struct_named(&self, f: &File, name: &str) -> Type {
        self.decl.structs.get(name).map_or_else(Type::default, |&s| struct_type(f, s))
    }

    /// A literal pattern that names its groups has its own `regexp` and `RegexMatch`
    /// declarations -- the same names, so they are the same types to everything else --
    /// and the match's adds `groups`, whose fields are the names: `m.groups.year` is then a
    /// checked field, read as m.captures.at(i). A regexp whose pattern is not known here (a
    /// property, one made while running) gives the plain RegexMatch, read by
    /// m.group("year").
    pub fn regexp_type(&mut self, f: &mut File, regex: i32) -> Type {
        let plain = self.struct_named(f, "regexp");
        if regex < 0 || regex as usize >= f.regexes.len() || f.regexes[regex as usize].names.is_empty() || plain.st.is_none() {
            return plain;
        }
        let lit = &f.regexes[regex as usize];
        let key = format!("{}/{}", lit.flags, lit.source);
        if let Some(&re) = self.regex_decls.regexp_of.get(&key) {
            return struct_type(f, re);
        }
        let names = lit.names.clone();
        let base = super::builtins::REGEX_BASE;
        let groups_id = StructId(base + f.regex_structs.len() as u32);
        let mut groups = StructDecl { name: "RegexGroups".into(), cxx: "std::vector<std::string>".into(), builtin: true, ..StructDecl::default() };
        for (g, n) in names.iter().enumerate() {
            if !n.is_empty() {
                groups.fields.push(FieldDecl { name: n.clone(), ty: Type::of(TypeKind::String), cxx: format!("at({g})"), ..FieldDecl::default() });
            }
        }
        f.regex_structs.push(groups);
        let match_plain = self.struct_named(f, "RegexMatch");
        let mut m = struct_decl(f, match_plain.st.expect("RegexMatch is a value type")).clone();
        m.fields.push(FieldDecl { name: "groups".into(), ty: struct_type(f, groups_id), cxx: "captures".into(), ..FieldDecl::default() });
        let match_id = StructId(base + f.regex_structs.len() as u32);
        f.regex_structs.push(m);
        let re = struct_decl(f, plain.st.expect("checked")).clone();
        let re_id = StructId(base + f.regex_structs.len() as u32);
        f.regex_structs.push(re);
        self.regex_decls.match_of.insert(re_id, match_id);
        self.regex_decls.regexp_of.insert(key, re_id);
        struct_type(f, re_id)
    }

    pub fn match_type_for(&self, f: &File, re: &Type) -> Type {
        match re.st.and_then(|s| self.regex_decls.match_of.get(&s)) {
            Some(&m) => struct_type(f, m),
            None => self.struct_named(f, "RegexMatch"),
        }
    }

    /// re.test(s) and re.exec(s) move a g or y regexp's lastIndex, so a binding calling one
    /// gives a different answer each time it is worked out. A literal is a new regexp each
    /// time, as in JavaScript, so it is exempt.
    pub fn stateful_call(&mut self, f: &File, e: &Expr, env: &Env, what: &str) {
        let Some(o) = e.object.as_deref() else { return };
        if env.slot.is_none() || o.regex >= 0 {
            return;
        }
        // Said when the flags are known: a property written as a g or y literal.
        let Some(c) = env.comp else { return };
        if o.kind != ExprKind::Ident || self.is_local_or_param(env, &o.text) {
            return;
        }
        let Some(pi) = self.find_prop(f, c, &o.text) else { return };
        let p = &f.components[c.idx()].props[pi];
        let Some(init) = p.init.as_deref() else { return };
        use rdil_regex::flag::{GLOBAL, STICKY};
        if init.regex < 0 || f.regexes[init.regex as usize].bits & (GLOBAL | STICKY) as u32 == 0 {
            return;
        }
        self.d.warn(
            e.loc,
            format!(
                "'{what}' on a regexp with the g or y flag moves its lastIndex, so a binding calling it may answer differently each time it is worked out; call it from a handler, or use a literal pattern"
            ),
        );
    }

    /// A pattern written literally: parsed now, by the same parser the REGEX runtime uses,
    /// and kept for the emitter. The same pattern and flags written twice in a file share
    /// one. -1 if it is not a pattern, which has been reported.
    pub fn regex_literal(&mut self, f: &mut File, loc: Loc, pattern: &str, flags: &str) -> i32 {
        if let Some(i) = f.regexes.iter().position(|r| r.source == pattern && r.flags == flags) {
            return i as i32;
        }
        let p = match rdil_regex::parse(pattern, flags) {
            Ok(p) => p,
            Err(why) => {
                self.d.error(loc, format!("/{pattern}/{flags}: {why}"));
                return -1;
            }
        };
        let index = f.regexes.len();
        f.regexes.push(RegexLit {
            source: pattern.into(),
            flags: flags.into(),
            groups: p.groups as i32,
            bits: p.flags as u32,
            names: p.names.clone(),
            // R3: the Rust of its matcher (dilc writes the C++ one, regex_cxx())
            code: String::new(),
        });
        index as i32
    }

    pub fn unify(&mut self, a: Type, b: Type, loc: Loc, what: &str) -> Type {
        if a.kind == TypeKind::Unknown {
            return b;
        }
        if b.kind == TypeKind::Unknown {
            return a;
        }
        if a == b {
            return a;
        }
        if type_is_number(&a) && type_is_number(&b) {
            return Type::of(TypeKind::Real);
        }
        if a.kind == TypeKind::Handle && b.kind == TypeKind::Handle {
            return super::declare::handle_type("Item", None);
        }
        self.d.error(loc, format!("{what} have different types: {} and {}", type_name(&a), type_name(&b)));
        a
    }

    pub fn require_assignable(&mut self, f: &File, got: &Type, want: &Type, loc: Loc, what: &str) {
        if got.kind == TypeKind::Unknown || want.kind == TypeKind::Unknown || got == want {
            return;
        }
        // A Canvas style: a colour, a string read as one, a gradient or a
        // pattern.
        if builtin_named(want, "canvasstyle")
            && (got.kind == TypeKind::Color || got.kind == TypeKind::String || builtin_named(got, "canvasgradient") || builtin_named(got, "canvaspattern"))
        {
            return;
        }
        // A native object's pointer converts to its bases', as C++'s does.
        if got.kind == TypeKind::Native
            && want.kind == TypeKind::Native
            && let (Some(g), Some(w)) = (got.nt, want.nt)
        {
            let mut guard = 0;
            let mut b = f.native_types[g.idx()].base_nt;
            while let Some(x) = b
                && guard < 64
            {
                if x == w || f.native_types[x.idx()].name == f.native_types[w.idx()].name {
                    return;
                }
                b = f.native_types[x.idx()].base_nt;
                guard += 1;
            }
        }
        // A typed handle is an Item one; the other way takes `as`.
        if got.kind == TypeKind::Handle && item_handle(want) {
            return;
        }
        if got.kind == TypeKind::Handle && want.kind == TypeKind::Handle {
            let cast = if item_handle(got) { format!("; cast it, as in h as {}", want.name) } else { String::new() };
            self.d.error(loc, format!("{what} expects {}, got {}{cast}", type_name(want), type_name(got)));
            return;
        }
        // An int widens to a real. A real given to an int is cut toward zero by converted()
        // wherever a value is given (check_assign, the rule, S4-5); what reaches here is a
        // builtin's int argument, which is not converted.
        if got.kind == TypeKind::Real && want.kind == TypeKind::Int {
            self.d.error(loc, format!("{what} takes an int, not a real; convert it with Math.floor, Math.round, Math.ceil or Math.trunc"));
            return;
        }
        if type_is_number(got) && type_is_number(want) {
            return;
        }
        self.d.error(loc, format!("{what} expects {}, got {}", type_name(want), type_name(got)));
    }

    /// A percentage is only meaningful in width: or height:, where there is an axis to take
    /// a percentage of. affine() handles those; this is everywhere else.
    pub fn reject_percent(&mut self, e: &Expr) {
        // `10%-3` reads as ten percent minus three -- what `width: 50%-10` means -- where
        // JavaScript takes a remainder: said with the way to write that (dilc review
        // 2026-10-28b).
        if e.kind == ExprKind::Binary && (e.op == "-" || e.op == "+") && e.a.len() == 2 && e.a[0].kind == ExprKind::Number && e.a[0].unit == Unit::Percent {
            let n = super::cfmt::format_g(e.a[0].num);
            let word = if e.op == "-" { "minus" } else { "plus" };
            self.d.error(
                e.a[0].loc,
                format!("a percentage is only allowed in width: or height:; `{n}%{op}...` is {n} percent {word} the rest -- for the remainder, write `{n} % {op}...`", op = e.op),
            );
            self.reject_percent(&e.a[1]);
            return;
        }
        if e.kind == ExprKind::Number && e.unit == Unit::Percent {
            self.d.error(e.loc, "a percentage is only allowed in width: or height:");
        }
        for a in &e.a {
            self.reject_percent(a);
        }
        for p in &e.parts {
            if p.is_expr
                && let Some(x) = p.expr.as_deref()
            {
                self.reject_percent(x);
            }
        }
    }
}

/// Whether a struct id names one of sema's value types (point, size, ...).
pub fn is_value_type(id: StructId) -> bool {
    id.0 >= BUILTIN_BASE
}
