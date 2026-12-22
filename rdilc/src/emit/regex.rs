//! Regular expressions written literally (DECISIONS D45; dil_regex_cxx.cpp): each pattern
//! becomes its own matcher, the backtracking machine specialised to it, with its characters
//! and ranges written in -- so the device runs this pattern and parses none. Also the
//! `regexp` values and the built-ins that take one.

use super::{Ek, Emitter, rust_str};
use crate::ast::{Builtin as B, Expr, Type, TypeKind};
use rdil_regex::program::{Op, Program, flag};
use rdil_text::unicode;
use std::fmt::Write as _;

fn hex(v: u32) -> String {
    format!("0x{v:X}")
}

/// A class's test of `x`, inline when it is a few ranges and no case folding.
fn class_test(p: &Program, index: usize, name: &str, x: &str) -> String {
    let r = &p.classes[index];
    let icase = p.flags & flag::IGNORE_CASE != 0;
    if r.is_empty() {
        return "false".to_string();
    }
    if !icase && r.len() <= 6 {
        let tests: Vec<String> = r
            .iter()
            .map(|g| {
                if g.lo == g.hi {
                    format!("{x} == {}", hex(g.lo))
                } else if g.lo == 0 {
                    format!("{x} <= {}", hex(g.hi))
                } else {
                    format!("({x} >= {} && {x} <= {})", hex(g.lo), hex(g.hi))
                }
            })
            .collect();
        return format!("({})", tests.join(" || "));
    }
    let uni = p.flags & flag::UNICODE != 0;
    format!("rdil_ui::generated::regex::run::in_ranges(&{name}_C{index}, {x}, {icase}, {uni})")
}

/// The matcher of `p`: `<name>_run` and `<name>`, a MatchFn.
fn matcher(p: &Program, name: &str) -> String {
    let icase = p.flags & flag::IGNORE_CASE != 0;
    let multi = p.flags & flag::MULTILINE != 0;
    let dotall = p.flags & flag::DOT_ALL != 0;
    let uni = p.flags & flag::UNICODE != 0;
    let iu = icase && uni;
    let run = "rdil_ui::generated::regex::run";
    let mut o = String::new();
    // the classes that are not written inline
    for (k, r) in p.classes.iter().enumerate() {
        if r.is_empty() || (!icase && r.len() <= 6) {
            continue;
        }
        let ranges: Vec<String> = r.iter().map(|g| format!("rdil_ui::generated::regex::Range {{ lo: {}, hi: {} }}", hex(g.lo), hex(g.hi))).collect();
        let _ = writeln!(o, "#[allow(non_upper_case_globals)]\nstatic {name}_C{k}: [rdil_ui::generated::regex::Range; {}] = [{}];", r.len(), ranges.join(", "));
    }
    let _ = writeln!(o, "#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]\nfn {name}_run(c: &mut rdil_ui::generated::regex::Ctx, mut pc: i32, mut pos: i32, regs: &mut [i32]) -> bool {{\n    let mut bt = {run}::Backtrack::new();\n    loop {{\n        c.steps -= 1;\n        if c.steps < 0 {{\n            return false;\n        }}\n        match pc {{");
    // a character against the pattern's: one with no other case compares as it is
    let one = |at: &str, c: u32| {
        let ch = char::from_u32(c).unwrap_or('\u{FFFD}');
        let plain = !icase || (unicode::simple_upper(ch) == ch && unicode::simple_lower(ch) == ch && !unicode::cased(ch));
        if plain { format!("{at} == {}", hex(c)) } else { format!("{run}::same_canon({at}, {}, {uni})", hex(c)) }
    };
    let (here, back) = ("c.s[pos as usize]", "c.s[pos as usize - 1]");
    for (i, ins) in p.code.iter().enumerate() {
        let next = i + 1;
        let step = |test: String, move_by: &str| format!("if {test} {{ {move_by}pc = {next}; continue; }}");
        let body = match ins.op {
            Op::Char => step(format!("pos < c.n() && {}", one(here, ins.a as u32)), "pos += 1; "),
            Op::Any => step(if dotall { "pos < c.n()".to_string() } else { format!("pos < c.n() && !{run}::line_end({here})") }, "pos += 1; "),
            Op::Class => step(format!("pos < c.n() && {}{}", if ins.neg { "!" } else { "" }, class_test(p, ins.a as usize, name, here)), "pos += 1; "),
            Op::Split => format!("bt.branch({}, pos); pc = {}; continue;", ins.b, ins.a),
            Op::Jmp => format!("pc = {}; continue;", ins.a),
            Op::Save => format!("bt.save(c.caps, {}, pos); pc = {next}; continue;", ins.a),
            Op::Bol => step(format!("{run}::at_bol(c, pos, {multi})"), ""),
            Op::Eol => step(format!("{run}::at_eol(c, pos, {multi})"), ""),
            Op::WordB => step(format!("{}{run}::at_word_boundary(c, pos, {iu})", if ins.neg { "!" } else { "" }), ""),
            Op::BackRef => step(format!("{run}::backref(c, {}, &mut pos, {icase}, {uni})", ins.a), ""),
            Op::Mark => format!("bt.mark(regs, {}, pos); pc = {next}; continue;", ins.a),
            Op::Progress => step(format!("regs[{}] != pos", ins.a), ""),
            Op::Look => {
                let n = 2 * p.groups;
                let found = if ins.neg {
                    format!("if found {{ c.caps[..{n}].copy_from_slice(&snap); }}\n                if !found {{ pc = {}; continue; }}", ins.a)
                } else {
                    // what it captured, backed up past, goes back
                    format!("if found {{ for k in 0..{n} {{ if c.caps[k] != snap[k] {{ bt.keep(k, snap[k]); }} }} pc = {}; continue; }}", ins.a)
                };
                format!("\n                let mut snap = [0i32; {n}];\n                snap.copy_from_slice(&c.caps[..{n}]);\n                let found = {name}_run(c, {next}, pos, regs);\n                {found}")
            }
            // inside a lookbehind: the character before the position, moving left
            Op::CharB => step(format!("pos > 0 && {}", one(back, ins.a as u32)), "pos -= 1; "),
            Op::AnyB => step(if dotall { "pos > 0".to_string() } else { format!("pos > 0 && !{run}::line_end({back})") }, "pos -= 1; "),
            Op::ClassB => step(format!("pos > 0 && {}{}", if ins.neg { "!" } else { "" }, class_test(p, ins.a as usize, name, back)), "pos -= 1; "),
            Op::BackRefB => step(format!("{run}::backref_back(c, {}, &mut pos, {icase}, {uni})", ins.a), ""),
            Op::Reset => format!("for k in {}..{} {{ if c.caps[k] != -1 {{ bt.save(c.caps, k, -1); }} }} pc = {next}; continue;", ins.a, ins.b),
            Op::LookEnd | Op::Match => "return true;".to_string(),
        };
        let _ = writeln!(o, "            {i} => {{ {body} }}");
    }
    let _ = writeln!(o, "            _ => return false,\n        }}\n        match bt.fail(c.caps, regs) {{\n            Some((dil_pc, dil_pos)) => {{\n                pc = dil_pc;\n                pos = dil_pos;\n            }}\n            None => return false,\n        }}\n    }}\n}}");
    let _ = writeln!(o, "fn {name}(c: &mut rdil_ui::generated::regex::Ctx) -> bool {{\n    let mut regs = [-1i32; {}];\n    let start = c.start;\n    {name}_run(c, 0, start, &mut regs)\n}}", p.regs.max(1));
    o
}

impl<'a> Emitter<'a> {
    /// Each literal's matcher, and its value, made once on first use.
    pub(super) fn regex_defs(&self, o: &mut String) {
        for (i, r) in self.f.regexes.iter().enumerate() {
            let name = format!("dil_re{i}");
            let Ok(p) = rdil_regex::parse(&r.source, &r.flags) else {
                self.todo("a pattern rdilc cannot compile");
                continue;
            };
            let _ = writeln!(o, "\n// /{}/{}", r.source.replace(['\n', '\r'], " "), r.flags);
            o.push_str(&matcher(&p, &name));
            let names = if p.names.is_empty() { "None".to_string() } else { format!("Some(&[{}])", p.names.iter().map(|n| rust_str(n)).collect::<Vec<_>>().join(", ")) };
            let _ = writeln!(
                o,
                "#[allow(dead_code)]\nfn {name}_value() -> Regex {{\n    thread_local! {{\n        static VALUE: Regex = Regex::compiled({}, {}, {name}, {}, {}, {names});\n    }}\n    VALUE.with(Clone::clone)\n}}",
                rust_str(&r.source),
                rust_str(&r.flags),
                p.groups,
                p.flags
            );
        }
    }

    /// The value of literal `index`: with g or y, a regexp of its own each time.
    pub(super) fn regex_value(&self, index: i32) -> String {
        let Some(r) = usize::try_from(index).ok().and_then(|i| self.f.regexes.get(i)) else { return "Regex::default()".to_string() };
        let fresh = if r.flags.contains(['g', 'y']) { ".fresh()" } else { "" };
        format!("dil_re{index}_value(){fresh}")
    }

    pub(super) fn regex_rust_type(&self, t: &Type) -> Option<String> {
        let builtin = t.kind == TypeKind::Struct && t.st.is_some_and(|s| s.0 >= crate::sema::builtins::BUILTIN_BASE || s.0 >= crate::sema::builtins::REGEX_BASE);
        match t.name.as_str() {
            "regexp" if builtin => Some("Regex".to_string()),
            "RegexMatch" if builtin => Some("RegexMatch".to_string()),
            _ => None,
        }
    }

    /// The fields that are not one in rdil-regex: a regexp's `valid`, `error` and
    /// `lastIndex`, and `m.groups.<name>`, which sema made the capture's `at(g)`.
    pub(super) fn regex_field_read(&self, e: &Expr) -> Option<String> {
        let (of, fr) = (e.a.first()?, e.field?);
        let d = crate::sema::declare::struct_decl(self.f, fr.st);
        let field = &d.fields[fr.index as usize];
        let of = || self.ex(of, Ek::default());
        if let Some(g) = field.cxx.strip_prefix("at(") {
            return Some(format!("({}).get({}).cloned().unwrap_or_default()", of(), g.trim_end_matches(')')));
        }
        if d.name != "regexp" {
            return None;
        }
        Some(match field.name.as_str() {
            "valid" => format!("({}).is_valid()", of()),
            "error" => format!("({}).error.clone().unwrap_or_default()", of()),
            "lastIndex" => format!("({}).last_index()", of()),
            _ => return None,
        })
    }

    pub(super) fn regex_builtin(&self, e: &Expr) -> Option<String> {
        let obj = || e.object.as_deref().map_or_else(|| self.todo("a pattern method of nothing"), |o| format!("({})", self.ex(o, Ek::default())));
        let arg = |i: usize| e.a.get(i).map_or("\"\"".to_string(), |a| format!("({})", self.ex(a, Ek::default())));
        let by_pattern = e.a.first().is_some_and(|a| a.ty.kind == TypeKind::Struct);
        let int = Type::of(TypeKind::Int);
        Some(match e.builtin {
            B::RegExp if e.regex >= 0 => self.regex_value(e.regex),
            // one made while running goes to the parser and the interpreter
            B::RegExp => format!("Regex::new(&{}, &{})", arg(0), arg(1)),
            B::RegexTest => format!("{}.test(&{})", obj(), arg(0)),
            B::RegexExec => format!("{}.exec(&{})", obj(), arg(0)),
            B::MatchAll => format!("{}.match_all(&{})", arg(0), obj()),
            B::RegexGroup => format!("{}.group(&{}).to_string()", obj(), arg(0)),
            B::Match => format!("{}.match_(&{})", arg(0), obj()),
            B::Search => format!("{}.search(&{})", arg(0), obj()),
            B::Split if by_pattern => {
                let limit = e.a.get(1).map_or("-1".to_string(), |a| format!("(({}) as i32)", self.as_type(a, &int, Ek::default())));
                format!("{}.split(&{}, {limit})", arg(0), obj())
            }
            B::Replace | B::ReplaceAll if by_pattern => format!("{}.replace(&{}, &{}, {})", arg(0), obj(), arg(1), e.builtin == B::ReplaceAll),
            _ => return None,
        })
    }
}
