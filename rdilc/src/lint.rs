//! The linter, `rdilc --lint` (dilc's dil_lint.cpp).
//!
//! Runs over a file that sema has checked, so names are what they resolved to. The four
//! groups:
//!
//!   unused       what is declared and never used: locals, functions, properties,
//!                signals, imports; ids, struct fields and enum values (those three off
//!                by default)
//!   suspicious   self-assignment, an empty handler, a condition that is always one way,
//!                == on reals, arithmetic of literals, a local or parameter named like a
//!                property
//!   performance  a ListView over a model that does not reuse its delegates, a repeated
//!                block over a model (or over a list that is a scrolling page's whole
//!                content), a component that needs more than two layout passes, a picture
//!                decoded far bigger than it is shown
//!   a11y         a control or a tap target with no accessible name, a font size that does
//!                not follow the user's text size; text not passed through dTr (off)
//!
//! A property, function or signal of a component that this file does not instantiate is
//! left alone: it may be a screen's, read from native code, or a library component's.
//!
//! Suppression: `// dil-lint: disable <rule>[, <rule>]` at the end of a line,
//! `// dil-lint: disable-next-line <rule>` before a construct, `// dil-lint: disable-file
//! <rule>` anywhere. No rule named means every rule; a reason after `--`, `;` or `:` is
//! not read as rules. Findings are dilc's word for word (tools/tooling/lint_diff.py).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::ast::*;
use crate::diag::{Diags, Loc};
use crate::lexer::{lex, LexOptions, NativeLang, Tok, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LintLevel {
    Off,
    Warn,
    Error,
}

pub struct LintRule {
    pub id: &'static str,
    /// unused, suspicious, performance, a11y
    pub group: &'static str,
    /// by default
    pub level: LintLevel,
    pub summary: &'static str,
}

const fn rule(id: &'static str, group: &'static str, level: LintLevel, summary: &'static str) -> LintRule {
    LintRule { id, group, level, summary }
}

/// Every rule, in the order `--lint-rules` lists them.
pub static LINT_RULES: &[LintRule] = &[
    rule("unused-local", "unused", LintLevel::Warn, "a `let` that is never read"),
    rule("unused-function", "unused", LintLevel::Warn, "a function nothing calls"),
    rule("unused-property", "unused", LintLevel::Warn, "a property nothing reads"),
    rule("unused-signal", "unused", LintLevel::Warn, "a signal that is never emitted"),
    rule("unused-import", "unused", LintLevel::Warn, "an import nothing in the file uses"),
    rule("unused-id", "unused", LintLevel::Off, "an id nothing refers to"),
    rule("unused-field", "unused", LintLevel::Off, "a struct field nothing reads"),
    rule("unused-enum-value", "unused", LintLevel::Off, "an enum value nothing names"),
    rule("self-assign", "suspicious", LintLevel::Warn, "`x = x`"),
    rule("empty-handler", "suspicious", LintLevel::Warn, "a handler with nothing in it"),
    rule("constant-condition", "suspicious", LintLevel::Warn, "an `if`, `while` or `?:` that always goes one way"),
    rule("real-equality", "suspicious", LintLevel::Warn, "`==` or `!=` between two reals"),
    rule("constant-binding", "suspicious", LintLevel::Warn, "arithmetic of literals, which could be one literal"),
    rule("shadowing", "suspicious", LintLevel::Warn, "a local or parameter named like a property or an id"),
    rule("listview-no-reuse", "performance", LintLevel::Warn, "a ListView over a model without reuseItems"),
    rule(
        "repeat-over-model",
        "performance",
        LintLevel::Warn,
        "a repeated block over a model, or over a list that is a scrolling page's whole vertical content, \
         which a ListView would virtualise",
    ),
    rule("layout-passes", "performance", LintLevel::Warn, "a component that needs more than two layout passes"),
    rule("image-oversized", "performance", LintLevel::Warn, "a picture decoded far bigger than it is shown"),
    rule("unknown-suppression", "suspicious", LintLevel::Warn, "a dil-lint comment naming a rule that does not exist"),
    rule("a11y-no-name", "a11y", LintLevel::Warn, "a control or tap target with no accessible name"),
    rule("font-size-dp", "a11y", LintLevel::Warn, "a font size in dp, which does not follow the user's text size"),
    rule("i18n-untranslated", "a11y", LintLevel::Off, "text a person reads, not passed through dTr"),
];

fn find_rule(id: &str) -> Option<&'static LintRule> {
    LINT_RULES.iter().find(|r| r.id == id)
}

/// `--lint-rules`: every rule, its group and what it is by default (dilc's printf layout).
pub fn lint_rules_text() -> String {
    let mut s = String::new();
    for r in LINT_RULES {
        let lv = match r.level {
            LintLevel::Off => "off",
            LintLevel::Warn => "warn",
            LintLevel::Error => "error",
        };
        s.push_str(&format!("{:<20} {:<12} {:<6} {}\n", r.id, r.group, lv, r.summary));
    }
    s
}

#[derive(Clone, Debug)]
pub struct LintFinding {
    pub loc: Loc,
    pub rule: String,
    pub message: String,
    pub level: LintLevel,
}

/// The levels for a file: the defaults, with `.dillint` (the nearest one above the file)
/// applied. Unknown rule names in it come back in `problems`.
#[derive(Clone, Debug, Default)]
pub struct LintConfig {
    pub levels: Vec<(String, LintLevel)>,
    pub problems: Vec<String>,
}

impl LintConfig {
    pub fn level_of(&self, rule: &str) -> LintLevel {
        if let Some((_, lv)) = self.levels.iter().rev().find(|(r, _)| r == rule) {
            return *lv;
        }
        find_rule(rule).map_or(LintLevel::Off, |r| r.level)
    }
}

/// `.dillint` is a JSON object: `{ "rules": { "unused-id": "warn" } }`, or the rules at its
/// top level, read by a small JSON reader of its own.
struct DillintReader<'a> {
    t: &'a [u8],
    i: usize,
    cfg: &'a mut LintConfig,
    bad: bool,
}

impl DillintReader<'_> {
    fn ws(&mut self) {
        while self.i < self.t.len() && matches!(self.t[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.i < self.t.len() && self.t[self.i] == c {
            self.i += 1;
            return true;
        }
        false
    }
    fn fail(&mut self, why: &str) {
        if !self.bad {
            self.cfg.problems.push(format!(
                "not read past {why}; .dillint is a JSON object, {{ \"rules\": {{ \"<rule>\": \"off\" | \"warn\" | \"error\" }} }}"
            ));
        }
        self.bad = true;
    }
    fn string(&mut self, s: &mut Vec<u8>) -> bool {
        self.ws();
        if self.i >= self.t.len() || self.t[self.i] != b'"' {
            return false;
        }
        self.i += 1;
        while self.i < self.t.len() && self.t[self.i] != b'"' {
            if self.t[self.i] == b'\\' && self.i + 1 < self.t.len() {
                self.i += 1;
            }
            s.push(self.t[self.i]);
            self.i += 1;
        }
        if self.i >= self.t.len() {
            return false;
        }
        self.i += 1;
        true
    }
    fn value(&mut self, rules_obj: bool, level: Option<&mut Vec<u8>>, was_string: Option<&mut bool>) -> bool {
        self.ws();
        if self.i >= self.t.len() {
            return false;
        }
        if self.t[self.i] == b'{' {
            return self.object(rules_obj);
        }
        if self.t[self.i] == b'"' {
            let mut s = Vec::new();
            if !self.string(&mut s) {
                return false;
            }
            if let Some(l) = level {
                *l = s;
            }
            if let Some(w) = was_string {
                *w = true;
            }
            return true;
        }
        if self.t[self.i] == b'[' {
            self.i += 1;
            if self.eat(b']') {
                return true;
            }
            loop {
                if !self.value(false, None, None) {
                    return false;
                }
                if !self.eat(b',') {
                    break;
                }
            }
            return self.eat(b']');
        }
        let b = self.i;
        while self.i < self.t.len() && (self.t[self.i].is_ascii_alphanumeric() || matches!(self.t[self.i], b'-' | b'+' | b'.')) {
            self.i += 1;
        }
        self.i > b
    }
    fn object(&mut self, rules_obj: bool) -> bool {
        if !self.eat(b'{') {
            return false;
        }
        if self.eat(b'}') {
            return true;
        }
        loop {
            let mut key = Vec::new();
            if !self.string(&mut key) || !self.eat(b':') {
                return false;
            }
            let key = String::from_utf8_lossy(&key).into_owned();
            if !rules_obj && key == "rules" {
                self.ws();
                if self.i < self.t.len() && self.t[self.i] != b'{' {
                    self.cfg.problems.push("\"rules\" is an object of rule names to levels".into());
                    if !self.value(false, None, None) {
                        return false;
                    }
                } else if !self.object(true) {
                    return false;
                }
                if !self.eat(b',') {
                    break;
                }
                continue;
            }
            let mut lvs = Vec::new();
            let mut is_str = false;
            self.ws();
            let nested = self.i < self.t.len() && self.t[self.i] == b'{';
            if !self.value(false, Some(&mut lvs), Some(&mut is_str)) {
                return false;
            }
            let lvs = String::from_utf8_lossy(&lvs).into_owned();
            if !nested {
                if find_rule(&key).is_none() {
                    self.cfg.problems.push(format!("unknown rule '{key}'"));
                } else {
                    let lv = match lvs.as_str() {
                        "off" if is_str => Some(LintLevel::Off),
                        "warn" | "warning" if is_str => Some(LintLevel::Warn),
                        "error" if is_str => Some(LintLevel::Error),
                        _ => None,
                    };
                    match lv {
                        Some(lv) => self.cfg.levels.push((key, lv)),
                        None => self.cfg.problems.push(format!(
                            "rule '{key}': '{}' is not a level; write \"off\", \"warn\" or \"error\"",
                            if is_str { lvs.as_str() } else { "not a string" }
                        )),
                    }
                }
            }
            if !self.eat(b',') {
                break;
            }
        }
        self.eat(b'}')
    }
}

fn parse_dillint(text: &str, cfg: &mut LintConfig) {
    let mut r = DillintReader { t: text.as_bytes(), i: 0, cfg, bad: false };
    r.ws();
    if r.i >= r.t.len() {
        return;
    }
    if !r.object(false) {
        let at = r.i + 1;
        r.fail(&format!("byte {at}"));
        return;
    }
    r.ws();
    if r.i < r.t.len() {
        let at = r.i + 1;
        r.fail(&format!("byte {at} (text after the object)"));
    }
}

/// The `.dillint` nearest above `path`, read; the defaults when there is none.
pub fn lint_config_for(path: &str) -> LintConfig {
    let mut cfg = LintConfig::default();
    let abs = std::path::absolute(Path::new(path)).unwrap_or_else(|_| PathBuf::from(path));
    let mut dir = abs.parent().map(Path::to_path_buf);
    let mut depth = 0;
    while let Some(d) = dir {
        if depth >= 32 || d.as_os_str().is_empty() {
            break;
        }
        let p = d.join(".dillint");
        if p.exists()
            && let Some(text) = crate::loader::read_file(&p) {
                parse_dillint(&text, &mut cfg);
                break;
            }
        dir = d.parent().map(Path::to_path_buf);
        depth += 1;
    }
    cfg
}

// ---- walking the checked tree ---------------------------------------------------------

/// What a walk hands its visitor: every expression, and (when asked) every statement
/// before its own expressions.
enum Ev<'e> {
    Expr(&'e Expr),
    Stmt(&'e Stmt),
}

type Visit<'v> = dyn FnMut(Ev<'_>) + 'v;

fn walk_block(b: &Block, f: &mut Visit, stmts: bool) {
    for s in b {
        if stmts {
            f(Ev::Stmt(s));
        }
        walk_expr(s.target.as_deref(), f, stmts);
        walk_expr(s.value.as_deref(), f, stmts);
        walk_expr(s.end.as_deref(), f, stmts);
        walk_block(&s.body, f, stmts);
        walk_block(&s.else_body, f, stmts);
    }
}

fn walk_expr(e: Option<&Expr>, f: &mut Visit, stmts: bool) {
    let Some(e) = e else { return };
    f(Ev::Expr(e));
    for a in &e.a {
        walk_expr(Some(a), f, stmts);
    }
    walk_expr(e.object.as_deref(), f, stmts);
    for p in &e.parts {
        walk_expr(p.expr.as_deref(), f, stmts);
    }
    if let Some(b) = &e.block {
        walk_block(&b.borrow().stmts, f, stmts);
    }
}

/// Everything an element holds that can be read: its assignments, handlers, states,
/// repeated block's expressions and its children.
fn walk_element(file: &File, id: ElemId, f: &mut Visit, stmts: bool) {
    let el = file.elem(id);
    for a in &el.props {
        walk_expr(a.value.as_deref(), f, stmts);
    }
    for a in &el.material {
        walk_expr(a.value.as_deref(), f, stmts);
    }
    for h in &el.handlers {
        if !h.synthesized {
            walk_block(&h.body.stmts, f, stmts);
        }
    }
    for st in &el.states {
        walk_expr(st.when.as_deref(), f, stmts);
        for c in &st.changes {
            walk_expr(c.value.as_deref(), f, stmts);
        }
    }
    for p in &el.block_props {
        walk_expr(p.init.as_deref(), f, stmts);
    }
    for e in [&el.repeat_from, &el.repeat_to, &el.repeat_model, &el.repeat_cond, &el.repeat_active, &el.cal_month, &el.cal_year] {
        walk_expr(e.as_deref(), f, stmts);
    }
    for &c in &el.children {
        walk_element(file, c, f, stmts);
    }
}

fn walk_component(file: &File, c: &Component, f: &mut Visit, stmts: bool) {
    for p in &c.props {
        walk_expr(p.init.as_deref(), f, stmts);
        walk_expr(p.twoway.as_deref(), f, stmts);
    }
    for func in &c.funcs {
        walk_block(&func.body.stmts, f, stmts);
        for r in &func.reads {
            walk_expr(Some(r), f, stmts);
        }
    }
    if let Some(r) = c.root {
        walk_element(file, r, f, stmts);
    }
}

fn each_element(file: &File, id: ElemId, parent: Option<ElemId>, f: &mut dyn FnMut(ElemId, Option<ElemId>)) {
    f(id, parent);
    for &c in &file.elem(id).children {
        each_element(file, c, Some(id), f);
    }
}

/// Every element of a component's tree, with its parent, in dilc's order.
fn elements_of(file: &File, c: &Component) -> Vec<(ElemId, Option<ElemId>)> {
    let mut v = Vec::new();
    if let Some(r) = c.root {
        each_element(file, r, None, &mut |e, p| v.push((e, p)));
    }
    v
}

/// The function bodies and (non-synthesized) handler bodies of a component.
fn handler_bodies<'f>(file: &'f File, c: &'f Component) -> Vec<&'f Body> {
    let mut v: Vec<&Body> = c.funcs.iter().map(|f| &f.body).collect();
    for (e, _) in elements_of(file, c) {
        for h in &file.elem(e).handlers {
            if !h.synthesized {
                v.push(&h.body);
            }
        }
    }
    v
}

fn max_line_expr(e: Option<&Expr>) -> i32 {
    let Some(e) = e else { return 0 };
    let mut m = e.loc.line;
    for a in &e.a {
        m = m.max(max_line_expr(Some(a)));
    }
    m = m.max(max_line_expr(e.object.as_deref()));
    for p in &e.parts {
        m = m.max(max_line_expr(p.expr.as_deref()));
    }
    if let Some(b) = &e.block {
        m = m.max(max_line_block(&b.borrow().stmts));
    }
    m
}

fn max_line_stmt(s: &Stmt) -> i32 {
    let mut m = s.loc.line;
    m = m.max(max_line_expr(s.target.as_deref()));
    m = m.max(max_line_expr(s.value.as_deref()));
    m = m.max(max_line_expr(s.end.as_deref()));
    m = m.max(max_line_block(&s.body));
    m.max(max_line_block(&s.else_body))
}

fn max_line_block(b: &Block) -> i32 {
    b.iter().map(max_line_stmt).max().unwrap_or(0).max(0)
}

fn max_line_element(file: &File, id: ElemId) -> i32 {
    let el = file.elem(id);
    let mut m = el.loc.line;
    for a in el.props.iter().chain(&el.material) {
        m = m.max(a.loc.line.max(max_line_expr(a.value.as_deref())));
    }
    for h in &el.handlers {
        m = m.max(h.loc.line.max(max_line_block(&h.body.stmts)));
    }
    for st in &el.states {
        m = m.max(max_line_expr(st.when.as_deref()));
        for c in &st.changes {
            m = m.max(max_line_expr(c.value.as_deref()));
        }
    }
    for p in &el.block_props {
        m = m.max(p.loc.line.max(max_line_expr(p.init.as_deref())));
    }
    for e in [&el.repeat_from, &el.repeat_to, &el.repeat_model, &el.repeat_cond, &el.repeat_active] {
        m = m.max(max_line_expr(e.as_deref()));
    }
    for &c in &el.children {
        m = m.max(max_line_element(file, c));
    }
    m
}

fn assignment<'e>(el: &'e Element, name: &str) -> Option<&'e Assignment> {
    el.props.iter().find(|a| a.name == name)
}

fn is_literal(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Number | ExprKind::StringLit | ExprKind::BoolLit)
}

/// Arithmetic of number literals and nothing else, with at least one operator.
fn literal_arith(e: &Expr, ops: &mut i32) -> bool {
    if e.kind == ExprKind::Number {
        return e.unit == Unit::None || e.unit == Unit::Dp;
    }
    if e.kind == ExprKind::Unary && e.a.len() == 1 && (e.op == "-" || e.op == "+") {
        return literal_arith(&e.a[0], ops);
    }
    if e.kind == ExprKind::Binary && e.a.len() == 2 && matches!(e.op.as_str(), "+" | "-" | "*" | "/") {
        *ops += 1;
        return literal_arith(&e.a[0], ops) && literal_arith(&e.a[1], ops);
    }
    false
}

fn same_place(a: &Expr, b: &Expr) -> bool {
    if a.kind != b.kind
        || a.text != b.text
        || a.r#ref != b.r#ref
        || a.prop_index != b.prop_index
        || a.ref_elem != b.ref_elem
        || a.local != b.local
        || a.global != b.global
    {
        return false;
    }
    if a.kind != ExprKind::Ident && a.kind != ExprKind::Member {
        return false;
    }
    if a.object.is_some() != b.object.is_some() || a.a.len() != b.a.len() {
        return false;
    }
    if let (Some(x), Some(y)) = (&a.object, &b.object)
        && !same_place(x, y) {
            return false;
        }
    a.a.iter().zip(&b.a).all(|(x, y)| same_place(x, y))
}

fn has_letters(s: &str) -> bool {
    s.bytes().any(|c| c.is_ascii_alphabetic())
}

fn constant_condition(e: &Expr) -> bool {
    if e.kind == ExprKind::BoolLit {
        return true;
    }
    e.kind == ExprKind::Binary
        && e.a.len() == 2
        && is_literal(&e.a[0])
        && is_literal(&e.a[1])
        && matches!(e.op.as_str(), "==" | "!=" | "<" | ">" | "<=" | ">=")
}

fn comp_ref(c: CompId, index: usize) -> MemberRef {
    MemberRef { owner: Owner::Comp(c), list: 0, index: index as u32 }
}

// ---- the linter ----------------------------------------------------------------------

#[derive(Default)]
struct Directive {
    /// 0: the whole file
    line: i32,
    /// ...through this line, inclusive
    end_line: i32,
    next: bool,
    /// an element's own lines, when the construct that follows is an element
    ranges: Vec<(i32, i32)>,
    /// empty: every rule
    rules: BTreeSet<String>,
}

struct Linter<'a> {
    f: &'a File,
    path: &'a str,
    src: &'a str,
    cfg: &'a LintConfig,
    native: NativeLang,
    out: Vec<LintFinding>,
    seen: BTreeSet<(i32, i32, i32, String, String)>,
    toks: Vec<Token>,
    ident_count: BTreeMap<String, i32>,
    word_count: BTreeMap<String, i32>,
    dirs: Vec<Directive>,
    instantiated: BTreeSet<CompId>,
    read: BTreeSet<MemberRef>,
    watched: BTreeSet<MemberRef>,
    inst_read: BTreeSet<(CompId, String)>,
    emitted: BTreeSet<(CompId, String)>,
    called: BTreeSet<MemberRef>,
}

impl<'a> Linter<'a> {
    fn run(mut self) -> Vec<LintFinding> {
        self.lex_source();
        for k in 0..self.dirs.len() {
            if self.dirs[k].next {
                let mut d = std::mem::take(&mut self.dirs[k]);
                self.expand_next_line(&mut d);
                self.dirs[k] = d;
            }
        }
        self.gather_uses();
        let f = self.f;
        for (ci, c) in f.components.iter().enumerate() {
            if c.imported {
                continue;
            }
            let cid = CompId(ci as u32);
            self.unused(cid, c);
            self.suspicious(cid, c);
            self.performance(c);
            self.a11y(c);
        }
        self.unused_imports();
        self.unused_decls();

        let out = std::mem::take(&mut self.out);
        let mut kept: Vec<LintFinding> = out.into_iter().filter(|x| !self.suppressed(x)).collect();
        kept.sort_by_key(|a| (a.loc.line, a.loc.col));
        kept
    }

    fn say(&mut self, rule: &str, loc: Loc, msg: String) {
        let lv = self.cfg.level_of(rule);
        if lv == LintLevel::Off {
            return;
        }
        // What another file wrote is said where that file is linted.
        if loc.file != 0 {
            return;
        }
        // Sema copies some subtrees, so the same line can be walked twice: one finding.
        if !self.seen.insert((loc.file, loc.line, loc.col, rule.to_string(), msg.clone())) {
            return;
        }
        self.out.push(LintFinding { loc, rule: rule.to_string(), message: msg, level: lv });
    }

    // -- what the source says, token by token ------------------------------------------

    fn lex_source(&mut self) {
        let mut d = Diags::new("<lint>");
        self.toks = lex(self.src, &mut d, LexOptions { keep_comments: true, native: self.native, ..LexOptions::default() });
        let toks = std::mem::take(&mut self.toks);
        for t in &toks {
            match t.kind {
                Tok::Ident => *self.ident_count.entry(t.text.clone()).or_default() += 1,
                Tok::String | Tok::Raw => self.count_words(&t.text),
                Tok::Comment => self.read_directive(t),
                _ => {}
            }
        }
        self.toks = toks;
    }

    /// A name read inside a string's `{ }` or a native block counts as a use.
    fn count_words(&mut self, s: &str) {
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i].is_ascii_alphabetic() || b[i] == b'_' {
                let st = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                *self.word_count.entry(s[st..i].to_string()).or_default() += 1;
            } else {
                i += 1;
            }
        }
    }

    fn mentions(&self, name: &str) -> i32 {
        self.ident_count.get(name).copied().unwrap_or(0) + self.word_count.get(name).copied().unwrap_or(0)
    }

    fn read_directive(&mut self, t: &Token) {
        let Some(at) = t.text.find("dil-lint:") else { return };
        let after = &t.text[at + 9..];
        // `in >> verb`: the first word after any white space
        let trimmed = after.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let vend = trimmed.find(|c: char| c.is_ascii_whitespace()).unwrap_or(trimmed.len());
        let verb = &trimmed[..vend];
        let mut d = Directive::default();
        match verb {
            "disable-next-line" => {
                d.line = t.loc.line + 1;
                d.next = true;
            }
            "disable" => d.line = t.loc.line,
            "disable-file" => d.line = 0,
            _ => return,
        }
        d.end_line = d.line;
        // getline: the rest of that line
        let rest_all = &trimmed[vend..];
        let mut rest = rest_all.split('\n').next().unwrap_or("").to_string();
        for stop in ["--", ";", ":"] {
            if let Some(cut) = rest.find(stop) {
                rest.truncate(cut);
            }
        }
        rest.push(',');
        let mut one = String::new();
        for c in rest.chars() {
            if matches!(c, ',' | ' ' | '\t' | '*' | '/') {
                if !one.is_empty() {
                    if find_rule(&one).is_none() {
                        self.say("unknown-suppression", t.loc, format!("no lint rule is called '{one}'; this comment suppresses nothing"));
                    }
                    d.rules.insert(std::mem::take(&mut one));
                }
                one.clear();
            } else {
                one.push(c);
            }
        }
        self.dirs.push(d);
    }

    fn suppressed(&self, x: &LintFinding) -> bool {
        for d in &self.dirs {
            if !d.rules.is_empty() && !d.rules.contains(&x.rule) {
                continue;
            }
            if d.line == 0 {
                return true;
            }
            if x.loc.file != 0 {
                continue;
            }
            if d.ranges.is_empty() {
                if x.loc.line >= d.line && x.loc.line <= d.end_line {
                    return true;
                }
                continue;
            }
            if d.ranges.iter().any(|r| x.loc.line >= r.0 && x.loc.line <= r.1) {
                return true;
            }
        }
        false
    }

    /// An element's own lines: where it starts, and each assignment, handler, state and
    /// block property it writes -- not its children.
    fn own_lines(el: &Element) -> Vec<(i32, i32)> {
        let mut r = vec![(el.loc.line, el.loc.line)];
        for a in el.props.iter().chain(&el.material) {
            r.push((a.loc.line, a.loc.line.max(max_line_expr(a.value.as_deref()))));
        }
        for h in &el.handlers {
            if !h.synthesized {
                r.push((h.loc.line, h.loc.line.max(max_line_block(&h.body.stmts))));
            }
        }
        for st in &el.states {
            let w = max_line_expr(st.when.as_deref());
            if w > 0 {
                r.push((w, w));
            }
            for c in &st.changes {
                let v = max_line_expr(c.value.as_deref());
                if v > 0 {
                    r.push((v, v));
                }
            }
        }
        for p in &el.block_props {
            r.push((p.loc.line, p.loc.line.max(max_line_expr(p.init.as_deref()))));
        }
        for e in [&el.repeat_from, &el.repeat_to, &el.repeat_model, &el.repeat_cond, &el.repeat_active].into_iter().flatten() {
            if e.loc.file == 0 && e.loc.line > 0 {
                r.push((e.loc.line, e.loc.line.max(max_line_expr(Some(e)))));
            }
        }
        r
    }

    /// disable-next-line covers the construct that starts on the next line.
    fn expand_next_line(&self, d: &mut Directive) {
        let f = self.f;
        let (mut best_start, mut best_end) = (0, 0);
        let mut best_el: Option<ElemId> = None;
        let line = d.line;
        let mut offer = |at: Loc, end: i32, el: Option<ElemId>| {
            if at.file != 0 || at.line < line {
                return;
            }
            if best_start == 0 || at.line < best_start {
                best_start = at.line;
                best_end = at.line.max(end);
                best_el = el;
            }
        };
        for c in &f.components {
            if c.imported {
                continue;
            }
            for p in &c.props {
                if p.from_base {
                    continue;
                }
                offer(p.loc, max_line_expr(p.init.as_deref()).max(max_line_expr(p.twoway.as_deref())), None);
                let mut sf = |ev: Ev| {
                    if let Ev::Stmt(s) = ev {
                        offer(s.loc, max_line_stmt(s), None);
                    }
                };
                walk_expr(p.init.as_deref(), &mut sf, true);
                walk_expr(p.twoway.as_deref(), &mut sf, true);
            }
            for func in &c.funcs {
                offer(func.loc, max_line_block(&func.body.stmts), None);
                walk_block(&func.body.stmts, &mut |ev| {
                    if let Ev::Stmt(s) = ev {
                        offer(s.loc, max_line_stmt(s), None);
                    }
                }, true);
            }
            for cb in &c.callbacks {
                offer(cb.loc, cb.loc.line, None);
            }
            for (id, _) in elements_of(f, c) {
                let el = f.elem(id);
                if el.from_base {
                    continue;
                }
                offer(el.loc, max_line_element(f, id), Some(id));
                for a in &el.props {
                    offer(a.loc, max_line_expr(a.value.as_deref()), None);
                    walk_expr(a.value.as_deref(), &mut |ev| {
                        if let Ev::Stmt(s) = ev {
                            offer(s.loc, max_line_stmt(s), None);
                        }
                    }, true);
                }
                for h in &el.handlers {
                    offer(h.loc, max_line_block(&h.body.stmts), None);
                    walk_block(&h.body.stmts, &mut |ev| {
                        if let Ev::Stmt(s) = ev {
                            offer(s.loc, max_line_stmt(s), None);
                        }
                    }, true);
                }
                for p in &el.block_props {
                    offer(p.loc, max_line_expr(p.init.as_deref()), None);
                }
            }
        }
        if best_start > 0 {
            d.end_line = d.line.max(best_end);
        }
        if let Some(el) = best_el {
            d.ranges = Self::own_lines(f.elem(el));
            d.ranges.push((d.line, d.line));
        }
    }

    // -- who uses what -------------------------------------------------------------------

    fn gather_uses(&mut self) {
        let f = self.f;
        for (ci, c) in f.components.iter().enumerate() {
            let cid = CompId(ci as u32);
            for (id, _) in elements_of(f, c) {
                let el = f.elem(id);
                if let Some(i) = el.instance_of {
                    self.instantiated.insert(i);
                }
                for h in &el.handlers {
                    if let Some(p) = h.prop {
                        self.watched.insert(p);
                    }
                    if let Some(p) = h.inst_prop {
                        self.watched.insert(p);
                    }
                    if let Some(fr) = h.func_of {
                        self.called.insert(fr);
                    }
                    if !h.native.is_empty() {
                        self.count_words(&h.native);
                    }
                }
            }
            for func in &c.funcs {
                if !func.native.is_empty() {
                    self.count_words(&func.native);
                }
            }
            let nprops = c.props.len();
            walk_component(f, c, &mut |ev| {
                let Ev::Expr(e) = ev else { return };
                if e.r#ref == Ref::Prop && e.prop_index >= 0 && (e.prop_index as usize) < nprops {
                    self.read.insert(comp_ref(cid, e.prop_index as usize));
                }
                let inst = e.ref_elem.and_then(|r| f.elem(r).instance_of);
                if let Some(i) = inst {
                    self.inst_read.insert((i, e.text.clone()));
                }
                if let Some(fr) = e.func {
                    self.called.insert(fr);
                }
                if e.callee == Callee::Callback {
                    self.emitted.insert((cid, e.text.clone()));
                    if let Some(i) = inst {
                        self.emitted.insert((i, e.text.clone()));
                    }
                }
                if e.ty.kind == TypeKind::Handle
                    && let Some(tc) = e.ty.comp {
                        self.instantiated.insert(tc);
                    }
            }, false);
        }
    }

    // -- unused ------------------------------------------------------------------------

    fn unused(&mut self, cid: CompId, c: &Component) {
        let f = self.f;
        // Locals: a `let` whose index no expression reads.
        for b in handler_bodies(f, c) {
            let mut read = BTreeSet::new();
            walk_block(&b.stmts, &mut |ev| {
                if let Ev::Expr(e) = ev
                    && e.r#ref == Ref::Local {
                        read.insert(e.local);
                    }
            }, false);
            let mut found = Vec::new();
            walk_block(&b.stmts, &mut |ev| {
                if let Ev::Stmt(s) = ev
                    && s.kind == StmtKind::Let
                        && s.local >= 0
                        && !read.contains(&s.local)
                        && (s.local as usize) < b.locals.len()
                        && !s.name.starts_with('_')
                    {
                        found.push((s.loc, format!("'{}' is given a value and never read", s.name)));
                    }
            }, true);
            for (loc, m) in found {
                self.say("unused-local", loc, m);
            }
        }

        if !self.instantiated.contains(&cid) || c.base == "TestCase" {
            return;
        }

        for (i, p) in c.props.iter().enumerate() {
            if p.scope_elem.is_some() {
                continue;
            }
            if p.is_alias || p.is_default || p.is_state || p.hidden || p.from_base || p.persist || !p.bind_native.is_empty() || p.name.starts_with("dil_") {
                continue;
            }
            let r = comp_ref(cid, i);
            if self.read.contains(&r) || self.watched.contains(&r) || self.inst_read.contains(&(cid, p.name.clone())) {
                continue;
            }
            if self.word_count.contains_key(&p.name) {
                continue;
            }
            self.say("unused-property", p.loc, format!("property '{}' of {} is never read", p.name, c.name));
        }
        for (i, func) in c.funcs.iter().enumerate() {
            if func.from_base
                || func.loc.file != 0
                || self.called.contains(&comp_ref(cid, i))
                || func.replaceable
                || func.scope_elem.is_some()
                || self.word_count.contains_key(&func.name)
            {
                continue;
            }
            self.say("unused-function", func.loc, format!("function '{}' of {} is never called", func.name, c.name));
        }
        for cb in &c.callbacks {
            if cb.from_base || cb.loc.file != 0 || self.emitted.contains(&(cid, cb.name.clone())) || cb.own_handled || self.word_count.contains_key(&cb.name) {
                continue;
            }
            self.say("unused-signal", cb.loc, format!("signal '{}' of {} is never emitted", cb.name, c.name));
        }
    }

    fn unused_decls(&mut self) {
        let f = self.f;
        for c in &f.components {
            if c.imported || c.root.is_none() {
                continue;
            }
            for (id, _) in elements_of(f, c) {
                let el = f.elem(id);
                if !el.id.is_empty() && !el.made_id && !el.from_base && self.mentions(&el.id) <= 1 {
                    self.say("unused-id", el.loc, format!("id '{}' is never referred to", el.id));
                }
            }
        }
        for s in &f.structs {
            if s.imported || s.builtin {
                continue;
            }
            for fd in &s.fields {
                if self.mentions(&fd.name) <= 1 {
                    self.say("unused-field", fd.loc, format!("field '{}' of {} is never read", fd.name, s.name));
                }
            }
        }
        for en in &f.enums {
            if en.imported {
                continue;
            }
            for it in &en.items {
                if self.mentions(&it.name) <= 1 {
                    self.say("unused-enum-value", it.loc, format!("{}.{} is never named", en.name, it.name));
                }
            }
        }
    }

    /// An import whose file declares nothing this file names.
    fn unused_imports(&mut self) {
        let mut imports: Vec<(Loc, String)> = Vec::new();
        let t = &self.toks;
        for i in 0..t.len().saturating_sub(1) {
            if t[i].kind == Tok::Ident && t[i].text == "import" && t[i + 1].kind == Tok::String && (i == 0 || t[i - 1].loc.line < t[i].loc.line) {
                imports.push((t[i].loc, t[i + 1].text.clone()));
            }
        }
        let here = Path::new(self.path).parent().map(Path::to_path_buf).unwrap_or_default();
        for (loc, ipath) in imports {
            let mut files: Vec<PathBuf> = Vec::new();
            let p = here.join(&ipath);
            if p.is_dir() {
                if let Ok(rd) = std::fs::read_dir(&p) {
                    for de in rd.flatten() {
                        if de.path().extension().is_some_and(|e| e == "dil") {
                            files.push(de.path());
                        }
                    }
                }
            } else if p.exists() {
                files.push(p);
            } else {
                let mut q = p.into_os_string();
                q.push(".dil");
                let q = PathBuf::from(q);
                if q.exists() {
                    files.push(q);
                }
            }
            if files.is_empty() {
                continue;
            }
            let mut used = false;
            for fp in &files {
                let Some(text) = crate::loader::read_file(fp) else {
                    used = true;
                    break;
                };
                if declared_names(&text, self.native).iter().any(|n| self.ident_count.contains_key(n)) {
                    used = true;
                    break;
                }
            }
            if !used {
                self.say("unused-import", loc, format!("nothing from '{ipath}' is used here"));
            }
        }
    }

    // -- suspicious ------------------------------------------------------------------------

    fn suspicious(&mut self, cid: CompId, c: &Component) {
        let f = self.f;
        let mut names = BTreeSet::new();
        for p in &c.props {
            if !p.from_base && !p.hidden {
                names.insert(p.name.clone());
            }
        }
        for (id, _) in elements_of(f, c) {
            let el = f.elem(id);
            if !el.id.is_empty() {
                names.insert(el.id.clone());
            }
        }

        let mut found: Vec<(&'static str, Loc, String)> = Vec::new();
        walk_component(f, c, &mut |ev| match ev {
            Ev::Stmt(s) => {
                if s.kind == StmtKind::Assign && s.op == "=" && s.path.is_empty()
                    && let Some(v) = s.value.as_deref() {
                        let same = (s.tgt == Target::Prop
                            && s.prop.is_some()
                            && v.r#ref == Ref::Prop
                            && v.prop_index >= 0
                            && (v.prop_index as usize) < c.props.len()
                            && s.prop == Some(comp_ref(cid, v.prop_index as usize)))
                            || (s.tgt == Target::Local && v.r#ref == Ref::Local && v.local == s.local)
                            || s.target.as_deref().is_some_and(|t| same_place(t, v));
                        if same {
                            found.push(("self-assign", s.loc, "this gives something its own value".into()));
                        }
                    }
                if matches!(s.kind, StmtKind::If | StmtKind::While)
                    && let Some(v) = s.value.as_deref()
                        && constant_condition(v) {
                            let how = if v.kind == ExprKind::BoolLit { if v.bval { "true" } else { "false" } } else { "the same" };
                            found.push(("constant-condition", v.loc, format!("this condition is always {how}")));
                        }
                if s.kind == StmtKind::Let && names.contains(&s.name) {
                    found.push(("shadowing", s.loc, format!("'{}' hides the property or id of the same name", s.name)));
                }
            }
            Ev::Expr(e) => {
                if e.kind == ExprKind::Ternary && !e.a.is_empty() && constant_condition(&e.a[0]) {
                    found.push(("constant-condition", e.a[0].loc, "this `?:` always takes the same side".into()));
                }
                if e.kind == ExprKind::Binary
                    && (e.op == "==" || e.op == "!=")
                    && e.a.len() == 2
                    && e.a[0].ty.kind == TypeKind::Real
                    && e.a[1].ty.kind == TypeKind::Real
                    && !is_literal(&e.a[0])
                    && !is_literal(&e.a[1])
                {
                    found.push((
                        "real-equality",
                        e.loc,
                        format!(
                            "comparing two reals with '{}': a value worked out may miss by a little; compare with a tolerance, Math.abs(a - b) < 0.001",
                            e.op
                        ),
                    ));
                }
            }
        }, true);
        for (r, l, m) in found {
            self.say(r, l, m);
        }

        for func in &c.funcs {
            for p in &func.params {
                if names.contains(&p.name) {
                    self.say("shadowing", func.loc, format!("parameter '{}' of {} hides the property or id of the same name", p.name, func.name));
                }
            }
        }

        let constant_binding = |me: &mut Self, v: Option<&Expr>, loc: Loc, name: &str| {
            let mut ops = 0;
            if let Some(v) = v
                && literal_arith(v, &mut ops) && ops > 0 {
                    me.say("constant-binding", loc, format!("'{name}' is arithmetic of literals; write the number it comes to"));
                }
        };
        for p in &c.props {
            constant_binding(self, p.init.as_deref(), p.loc, &p.name);
        }
        for (id, _) in elements_of(f, c) {
            let el = f.elem(id);
            if el.from_base && !el.derived_root {
                continue;
            }
            for a in &el.props {
                if !el.from_base || a.from_derived {
                    constant_binding(self, a.value.as_deref(), a.loc, &a.name);
                }
            }
            for h in &el.handlers {
                if (!el.from_base || h.from_derived)
                    && h.body.stmts.is_empty()
                    && !h.is_native
                    && h.kind != HandlerKind::FuncOverride
                    && h.kind != HandlerKind::BackPressed
                    && h.kind != HandlerKind::AppClosing
                {
                    self.say(
                        "empty-handler",
                        h.loc,
                        format!(
                            "'{}' does nothing; if it is there to take the event from what is under it (an overlay), `// dil-lint: disable empty-handler` on its line says so",
                            h.name
                        ),
                    );
                }
            }
        }
    }

    // -- performance -------------------------------------------------------------------

    fn kind_name(&self, e: &Element) -> String {
        if !e.spelled.is_empty() {
            return e.spelled.clone();
        }
        match e.instance_of {
            Some(c) => self.f.components[c.idx()].name.clone(),
            None => e.kind.clone(),
        }
    }

    fn is_scroller(&self, e: &Element) -> bool {
        let k = self.kind_name(e);
        k == "ScrollView" || k == "Flickable"
    }

    /// The block is the scroll view's content, laid out down the page.
    fn is_scrolling_page(&self, id: ElemId) -> bool {
        let f = self.f;
        let Some(pid) = f.elem(id).parent else { return false };
        let p = f.elem(pid);
        let k = self.kind_name(p);
        if k != "Column" && k != "ColumnLayout" && k != "VerticalLayout" {
            return false;
        }
        match p.parent {
            Some(pp) if self.is_scroller(f.elem(pp)) => {}
            _ => return false,
        }
        p.children.iter().all(|&ch| ch == id)
    }

    fn performance(&mut self, c: &Component) {
        let f = self.f;
        if c.passes > 2 {
            self.say(
                "layout-passes",
                c.loc,
                format!(
                    "{} needs {} layout passes a frame; a binding that reads a size which depends on what it sizes costs one more each time (see the inspector's slot levels)",
                    c.name, c.passes
                ),
            );
        }
        const KEEP: &str = "; if every copy must exist (an overlay, an editor's pieces), `// dil-lint: disable-next-line repeat-over-model` keeps it";
        for (id, _) in elements_of(f, c) {
            let el = f.elem(id);
            if el.from_base {
                continue;
            }
            let kind = if el.spelled.is_empty() { el.kind.clone() } else { el.spelled.clone() };
            if kind == "ListView" || kind == "GridView" {
                let mut model: Option<&Expr> = assignment(el, "model").and_then(|m| m.value.as_deref());
                for &ch in &el.children {
                    let che = f.elem(ch);
                    if model.is_none() && che.repeat && che.repeat_model.is_some() {
                        model = che.repeat_model.as_deref();
                    }
                }
                if let Some(m) = model
                    && (m.ty.kind == TypeKind::Model || m.ty.kind == TypeKind::List) && assignment(el, "reuseItems").is_none() {
                        self.say(
                            "listview-no-reuse",
                            el.loc,
                            format!("this {kind} makes a new delegate for every row that scrolls in; `reuseItems: true` keeps a few and hands them the next rows"),
                        );
                    }
            }
            if let (true, Some(m)) = (el.repeat, el.repeat_model.as_deref()) {
                if m.ty.kind == TypeKind::Model && !el.in_view {
                    self.say(
                        "repeat-over-model",
                        el.loc,
                        format!("a repeated block makes a copy for every row of a model, shown or not; a ListView makes only the rows on screen{KEEP}"),
                    );
                } else if m.ty.kind == TypeKind::List && m.kind != ExprKind::ListLit && !el.in_view && self.is_scrolling_page(id) {
                    self.say(
                        "repeat-over-model",
                        el.loc,
                        format!(
                            "this repeated block is the whole of a scrolling page: it makes a copy for every row of the list, on screen or not; a ListView over the same list makes only the rows in view{KEEP}"
                        ),
                    );
                }
            }
            if el.kind == "Image" && el.image_w > 0 && el.image_h > 0 {
                let (w, h) = (literal_size(el, "width"), literal_size(el, "height"));
                if (w > 0.0 && el.image_w as f64 > 4.0 * w) || (h > 0.0 && el.image_h as f64 > 4.0 * h) {
                    let ws = if w > 0.0 { (w as i32).to_string() } else { "?".into() };
                    let hs = if h > 0.0 { (h as i32).to_string() } else { "?".into() };
                    self.say(
                        "image-oversized",
                        el.loc,
                        format!(
                            "'{}' is {} x {} px for a box of {ws} x {hs} dp; give it `sourceSize`, or ship a smaller picture",
                            el.image_path, el.image_w, el.image_h
                        ),
                    );
                }
            }
        }
    }

    // -- accessibility and i18n ------------------------------------------------------------

    fn a11y(&mut self, c: &Component) {
        let f = self.f;
        const NAMED: [&str; 7] = ["Button", "ToolButton", "RoundButton", "DelayButton", "ItemDelegate", "TabButton", "MenuItem"];
        const TEXT: [&str; 6] = ["text", "title", "placeholderText", "ToolTip.text", "label", "subtitle"];
        for (id, parent) in elements_of(f, c) {
            let el = f.elem(id);
            if el.from_base {
                continue;
            }
            let named = el.has_accessible || el.stripped_accessible || assignment(el, "Accessible.name").is_some();
            if let Some(ic) = el.instance_of {
                let iname = &f.components[ic.idx()].name;
                if NAMED.contains(&iname.as_str()) && !named {
                    let t = assignment(el, "text");
                    let empty = match t.and_then(|t| t.value.as_deref()) {
                        None => true,
                        Some(v) => v.kind == ExprKind::StringLit && v.text.is_empty(),
                    };
                    if empty {
                        self.say(
                            "a11y-no-name",
                            el.loc,
                            format!("this {iname} has no text, so a screen reader has nothing to call it; give it `Accessible.name`"),
                        );
                    }
                }
                // A control that says its value and nothing of what the value is (controls
                // audit 2027-01-01g): "60", not "Volume, 60".
                const VALUED: [&str; 4] = ["Slider", "Dial", "Tumbler", "SpinBox"];
                if VALUED.contains(&iname.as_str()) && !named {
                    self.say(
                        "a11y-no-name",
                        el.loc,
                        format!("this {iname} tells a screen reader its value and not what the value is of; give it `Accessible.name`"),
                    );
                }
            }
            if (el.kind == "MouseArea" || el.kind == "TapHandler")
                && let Some(pid) = parent {
                    let p = f.elem(pid);
                    if p.instance_of.is_none() && !p.has_accessible && !p.stripped_accessible && assignment(p, "Accessible.name").is_none() {
                        let taps = el.handlers.iter().any(|h| h.name == "onClicked" || h.name == "onTapped" || h.name == "onPressed");
                        if taps {
                            let pk = if p.spelled.is_empty() { &p.kind } else { &p.spelled };
                            self.say(
                                "a11y-no-name",
                                el.loc,
                                format!("a tap target that a screen reader cannot name; give the {pk} it is in `Accessible.role` and `Accessible.name`"),
                            );
                        }
                    }
                }
            for a in &el.props {
                if let Some(v) = a.value.as_deref() {
                    if (a.name == "font.pixelSize" || a.name == "pixelSize" || a.name == "fontSize")
                        && v.kind == ExprKind::Number
                        && (v.unit == Unit::None || v.unit == Unit::Dp)
                    {
                        let num = crate::sema::cfmt::format_g(v.num);
                        self.say(
                            "font-size-dp",
                            a.loc,
                            format!("'{}: {num}' stays the same size whatever text size the person chose; {num}sp follows it", a.name),
                        );
                    }
                    if TEXT.contains(&a.name.as_str())
                        && ((v.kind == ExprKind::StringLit && has_letters(&v.text)) || (v.kind == ExprKind::Interp && v.parts.iter().any(|p| !p.is_expr && has_letters(&p.literal))))
                    {
                        self.say("i18n-untranslated", a.loc, format!("'{}' is text a person reads; pass it through dTr() to translate it", a.name));
                    }
                }
            }
        }
    }
}

fn literal_size(el: &Element, name: &str) -> f64 {
    let Some(v) = assignment(el, name).and_then(|a| a.value.as_deref()) else { return 0.0 };
    if v.kind != ExprKind::Number || (v.unit != Unit::None && v.unit != Unit::Dp) {
        return 0.0;
    }
    v.num
}

/// The names a file declares at its top level: components, structs, enums, globals and
/// native declarations.
fn declared_names(text: &str, native: NativeLang) -> Vec<String> {
    let mut d = Diags::new("<lint>");
    let t = lex(text, &mut d, LexOptions { native, ..LexOptions::default() });
    let mut out = Vec::new();
    let mut depth = 0;
    for i in 0..t.len() {
        if t[i].kind == Tok::Punct && matches!(t[i].text.as_str(), "{" | "[" | "(") {
            depth += 1;
        } else if t[i].kind == Tok::Punct && matches!(t[i].text.as_str(), "}" | "]" | ")") {
            depth -= 1;
        }
        if depth != 0 || t[i].kind != Tok::Ident {
            continue;
        }
        let kw = matches!(t[i].text.as_str(), "struct" | "enum" | "global" | "type" | "object" | "element");
        if kw && i + 1 < t.len() && t[i + 1].kind == Tok::Ident {
            out.push(t[i + 1].text.clone());
        } else if (i + 2 < t.len() && t[i + 1].kind == Tok::Punct && t[i + 1].text == ":" && t[i + 2].kind == Tok::Ident)
            || (i + 1 < t.len() && t[i + 1].kind == Tok::Punct && t[i + 1].text == "{" && t[i].text.as_bytes().first().is_some_and(|c| c.is_ascii_uppercase()))
        {
            // `Card : Rectangle {` or `Card {`
            out.push(t[i].text.clone());
        }
    }
    out
}

/// The findings for one checked file, suppression comments in `source` applied, in source
/// order.
pub fn lint_file(file: &File, path: &str, source: &str, cfg: &LintConfig, native: NativeLang) -> Vec<LintFinding> {
    Linter {
        f: file,
        path,
        src: source,
        cfg,
        native,
        out: Vec::new(),
        seen: BTreeSet::new(),
        toks: Vec::new(),
        ident_count: BTreeMap::new(),
        word_count: BTreeMap::new(),
        dirs: Vec::new(),
        instantiated: BTreeSet::new(),
        read: BTreeSet::new(),
        watched: BTreeSet::new(),
        inst_read: BTreeSet::new(),
        emitted: BTreeSet::new(),
        called: BTreeSet::new(),
    }
    .run()
}
